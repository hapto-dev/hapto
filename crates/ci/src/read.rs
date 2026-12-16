//! Reading a message from a SysEx's bytes.
//!
//! Each field is read through a [`Reader`], which returns `None` once the bytes
//! run out, so a body that is shorter than its fields reads as malformed and
//! nothing indexes past the end. Bytes after the last field that the crate
//! knows are ignored. MIDI-CI's section 5.3 asks that of a message from a
//! later version, and the crate allows it at every version, so that a
//! responder can reply to a device that pads its messages. A conformance check
//! finds the padding by comparing a message's length with its
//! [`wire_len`](Message::wire_len).

use crate::message::sub;
use crate::{
    Acknowledgement, Address, Body, Categories, Discovery, Header, Identity, Message, Muid,
    ProfileId, ProfileIds, PropertyCapabilities, PropertyChunk, ReadError, ReportKinds,
};

/// The first byte of a Universal Non-Real Time SysEx.
pub(crate) const UNIVERSAL: u8 = 0x7E;
/// The Sub-ID#1 of every MIDI-CI message.
pub(crate) const MIDI_CI: u8 = 0x0D;
/// The version bits that MIDI-CI reserves for later major versions. MIDI-CI
/// numbers a byte's bits from 1, so the bits 7 to 5 that its section 5.2.1
/// reserves are bits 6 to 4 here, and bits 3 to 0 hold the minor version.
/// The top bit is the SysEx status bit, which no data byte sets.
pub(crate) const RESERVED_VERSION_BITS: u8 = 0x70;

/// A cursor over a message's bytes.
pub(crate) struct Reader<'a> {
    pub(crate) rest: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Returns a cursor at the start of `bytes`.
    pub(crate) const fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { rest: bytes }
    }

    /// Takes the next `len` bytes.
    pub(crate) fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.rest.split_at_checked(len)?;
        self.rest = rest;
        Some(head)
    }

    /// Takes the next byte.
    pub(crate) fn byte(&mut self) -> Option<u8> {
        let (&byte, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(byte)
    }

    /// Takes the next `N` bytes as an array.
    pub(crate) fn array<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    /// Takes a 14-bit value, two bytes, lowest first.
    pub(crate) fn bits14(&mut self) -> Option<u16> {
        let [low, high] = self.array()?;
        Some(u16::from(low) | u16::from(high) << 7)
    }

    /// Takes a 28-bit value, four bytes, lowest first.
    fn bits28(&mut self) -> Option<u32> {
        let [a, b, c, d] = self.array()?;
        Some(u32::from(a) | u32::from(b) << 7 | u32::from(c) << 14 | u32::from(d) << 21)
    }

    /// Takes a MUID.
    fn muid(&mut self) -> Option<Muid> {
        Muid::from_bytes(self.array()?)
    }

    /// Takes a profile ID.
    fn profile(&mut self) -> Option<ProfileId> {
        self.array().map(ProfileId)
    }

    /// Takes a 14-bit length and that many bytes.
    fn slice14(&mut self) -> Option<&'a [u8]> {
        let len = self.bits14()?;
        self.take(usize::from(len))
    }
}

impl<'a> Message<'a> {
    /// Reads a MIDI-CI message that came on UMP group `group` from a SysEx's
    /// bytes, given without the `F0` and the `F7`.
    ///
    /// The message borrows `sysex`, and reading allocates nothing. It reads
    /// the fields of the message's own version, as [`Body`] says, and ignores
    /// bytes after them. Reading is lenient about what MIDI-CI allows, such as
    /// a message's address, so that a responder can reply to what it can
    /// read, and [`Message::check_rules`] checks those rules.
    ///
    /// # Examples
    ///
    /// ```
    /// use hapto_ci::{Body, Message, ProfileId};
    ///
    /// // A Profile Details Inquiry for the Piano Profile's target 0x40, on
    /// // channel 1 (the Piano Profile's Table 21).
    /// let bytes = [
    ///     0x7E, 0x00, 0x0D, 0x28, 0x02,
    ///     0x01, 0x02, 0x03, 0x04, // the initiator's MUID
    ///     0x05, 0x06, 0x07, 0x08, // the piano's
    ///     0x7E, 0x20, 0x00, 0x01, 0x01, 0x40,
    /// ];
    /// let message = Message::read(0, &bytes)?;
    /// let piano = ProfileId::standard(0x20, 0x00, 0x01, 0x01);
    /// assert_eq!(message.body, Body::DetailsInquiry { profile: piano, target: 0x40 });
    /// # Ok::<(), hapto_ci::ReadError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// - [`ReadError::NotSevenBit`] when a byte has its top bit set.
    /// - [`ReadError::NotCi`] when the bytes don't start as a MIDI-CI message.
    /// - [`ReadError::Address`] when the Device ID is a reserved one.
    /// - [`ReadError::ShortHeader`] when the bytes end inside the header.
    /// - [`ReadError::Version`] when the version sets a reserved bit.
    /// - [`ReadError::Malformed`] when the bytes end before the body's last
    ///   field.
    pub fn read(group: u8, sysex: &'a [u8]) -> Result<Message<'a>, ReadError> {
        if !sysex.is_ascii() {
            return Err(ReadError::NotSevenBit);
        }
        let mut reader = Reader { rest: sysex };
        let (Some(UNIVERSAL), Some(device), Some(MIDI_CI)) =
            (reader.byte(), reader.byte(), reader.byte())
        else {
            return Err(ReadError::NotCi);
        };
        let address = Address::from_byte(device).ok_or(ReadError::Address(device))?;
        let (Some(sub_id), Some(version), Some(source), Some(destination)) =
            (reader.byte(), reader.byte(), reader.muid(), reader.muid())
        else {
            return Err(ReadError::ShortHeader);
        };
        let header = Header {
            group,
            address,
            sub_id,
            version,
            source,
            destination,
        };
        if version & RESERVED_VERSION_BITS != 0 {
            return Err(ReadError::Version(header));
        }
        let body = body(sub_id, version >= 2, reader).ok_or(ReadError::Malformed(header))?;
        Ok(Message {
            group,
            address,
            version,
            source,
            destination,
            body,
        })
    }
}

/// Reads a body of message `sub_id`, with version 2's fields when `v2` is
/// set.
fn body(sub_id: u8, v2: bool, mut reader: Reader<'_>) -> Option<Body<'_>> {
    let known = match sub_id {
        0x20..=0x2F => profile(sub_id, v2, &mut reader)?,
        0x30..=0x3F => property(sub_id, v2, &mut reader)?,
        0x40..=0x4F => process(sub_id, &mut reader)?,
        0x70..=0x7F => management(sub_id, v2, &mut reader)?,
        _ => None,
    };
    Some(known.unwrap_or(Body::Unknown {
        sub_id,
        data: reader.rest,
    }))
}

/// Reads a management message. The outer `None` is a malformed one, and the
/// inner `None` a Sub-ID#2 that MIDI-CI doesn't define.
fn management<'a>(sub_id: u8, v2: bool, reader: &mut Reader<'a>) -> Option<Option<Body<'a>>> {
    Some(Some(match sub_id {
        sub::DISCOVERY => Body::Discovery(discovery(v2, reader)?),
        sub::DISCOVERY_REPLY => {
            let device = discovery(v2, reader)?;
            let function_block = if v2 {
                Some(reader.byte()?).filter(|&block| block != 0x7F)
            } else {
                None
            };
            Body::DiscoveryReply {
                device,
                function_block,
            }
        }
        sub::ENDPOINT_INQUIRY => Body::EndpointInquiry {
            status: reader.byte()?,
        },
        sub::ENDPOINT_REPLY => Body::EndpointReply {
            status: reader.byte()?,
            data: reader.slice14()?,
        },
        sub::ACK => Body::Ack(acknowledgement(reader)?),
        sub::INVALIDATE_MUID => Body::InvalidateMuid {
            target: reader.muid()?,
        },
        // A version 1 NAK has no fields.
        sub::NAK if v2 => Body::Nak(acknowledgement(reader)?),
        sub::NAK => Body::Nak(Acknowledgement::default()),
        _ => return Some(None),
    }))
}

/// Reads what Discovery and its reply announce.
fn discovery(v2: bool, reader: &mut Reader<'_>) -> Option<Discovery> {
    let identity = Identity {
        manufacturer: reader.array()?,
        family: reader.bits14()?,
        model: reader.bits14()?,
        revision: reader.array()?,
    };
    Some(Discovery {
        identity,
        categories: Categories::from_bits(reader.byte()?)?,
        max_sysex: reader.bits28()?,
        output_path: if v2 { reader.byte()? } else { 0 },
    })
}

/// Reads the fields of an ACK or a version 2 NAK.
fn acknowledgement<'a>(reader: &mut Reader<'a>) -> Option<Acknowledgement<'a>> {
    Some(Acknowledgement {
        original: reader.byte()?,
        status: reader.byte()?,
        status_data: reader.byte()?,
        details: reader.array()?,
        text: reader.slice14()?,
    })
}

/// Reads a Profile Configuration message, as [`management`] does.
fn profile<'a>(sub_id: u8, v2: bool, reader: &mut Reader<'a>) -> Option<Option<Body<'a>>> {
    Some(Some(match sub_id {
        sub::PROFILE_INQUIRY => Body::ProfileInquiry,
        sub::PROFILE_REPLY => Body::ProfileReply {
            enabled: profile_ids(reader)?,
            disabled: profile_ids(reader)?,
        },
        sub::SET_PROFILE_ON => Body::SetProfileOn {
            profile: reader.profile()?,
            channels: if v2 { reader.bits14()? } else { 0 },
        },
        sub::SET_PROFILE_OFF => {
            let profile = reader.profile()?;
            // Version 2 added two reserved bytes.
            if v2 {
                reader.take(2)?;
            }
            Body::SetProfileOff { profile }
        }
        sub::PROFILE_ENABLED => Body::ProfileEnabled {
            profile: reader.profile()?,
            channels: if v2 { reader.bits14()? } else { 0 },
        },
        sub::PROFILE_DISABLED => Body::ProfileDisabled {
            profile: reader.profile()?,
            channels: if v2 { reader.bits14()? } else { 0 },
        },
        sub::PROFILE_ADDED => Body::ProfileAdded {
            profile: reader.profile()?,
        },
        sub::PROFILE_REMOVED => Body::ProfileRemoved {
            profile: reader.profile()?,
        },
        sub::DETAILS_INQUIRY => Body::DetailsInquiry {
            profile: reader.profile()?,
            target: reader.byte()?,
        },
        sub::DETAILS_REPLY => Body::DetailsReply {
            profile: reader.profile()?,
            target: reader.byte()?,
            data: reader.slice14()?,
        },
        sub::PROFILE_DATA => {
            let profile = reader.profile()?;
            let len = usize::try_from(reader.bits28()?).ok()?;
            Body::ProfileData {
                profile,
                data: reader.take(len)?,
            }
        }
        _ => return Some(None),
    }))
}

/// Reads a count of profile IDs, then the IDs.
fn profile_ids<'a>(reader: &mut Reader<'a>) -> Option<ProfileIds<'a>> {
    let count = usize::from(reader.bits14()?);
    ProfileIds::from_wire(reader.take(count.checked_mul(5)?)?)
}

/// Reads a Property Exchange message, as [`management`] does.
fn property<'a>(sub_id: u8, v2: bool, reader: &mut Reader<'a>) -> Option<Option<Body<'a>>> {
    Some(Some(match sub_id {
        sub::PROPERTY_CAPABILITIES => Body::PropertyCapabilities(capabilities(v2, reader)?),
        sub::PROPERTY_CAPABILITIES_REPLY => {
            Body::PropertyCapabilitiesReply(capabilities(v2, reader)?)
        }
        sub::PROPERTY_GET => Body::PropertyGet(chunk(reader)?),
        sub::PROPERTY_GET_REPLY => Body::PropertyGetReply(chunk(reader)?),
        sub::PROPERTY_SET => Body::PropertySet(chunk(reader)?),
        sub::PROPERTY_SET_REPLY => Body::PropertySetReply(chunk(reader)?),
        sub::SUBSCRIPTION => Body::Subscription(chunk(reader)?),
        sub::SUBSCRIPTION_REPLY => Body::SubscriptionReply(chunk(reader)?),
        sub::NOTIFY => Body::Notify(chunk(reader)?),
        _ => return Some(None),
    }))
}

/// Reads Property Exchange's capabilities.
fn capabilities(v2: bool, reader: &mut Reader<'_>) -> Option<PropertyCapabilities> {
    let requests = reader.byte()?;
    let (major, minor) = if v2 {
        (reader.byte()?, reader.byte()?)
    } else {
        (0, 0)
    };
    Some(PropertyCapabilities {
        requests,
        major,
        minor,
    })
}

/// Reads one chunk of a Property Exchange message.
fn chunk<'a>(reader: &mut Reader<'a>) -> Option<PropertyChunk<'a>> {
    Some(PropertyChunk {
        request: reader.byte()?,
        header: reader.slice14()?,
        chunks: reader.bits14()?,
        chunk: reader.bits14()?,
        data: reader.slice14()?,
    })
}

/// Reads a Process Inquiry message, as [`management`] does.
fn process<'a>(sub_id: u8, reader: &mut Reader<'a>) -> Option<Option<Body<'a>>> {
    Some(Some(match sub_id {
        sub::PROCESS_CAPABILITIES => Body::ProcessCapabilities,
        sub::PROCESS_CAPABILITIES_REPLY => Body::ProcessCapabilitiesReply {
            features: reader.byte()?,
        },
        sub::REPORT_INQUIRY => Body::ReportInquiry {
            control: reader.byte()?,
            kinds: report_kinds(reader)?,
        },
        sub::REPORT_REPLY => Body::ReportReply(report_kinds(reader)?),
        sub::REPORT_END => Body::ReportEnd,
        _ => return Some(None),
    }))
}

/// Reads a report's three bitmaps and the reserved byte among them.
fn report_kinds(reader: &mut Reader<'_>) -> Option<ReportKinds> {
    let system = reader.byte()?;
    let _reserved = reader.byte()?;
    Some(ReportKinds {
        system,
        channel: reader.byte()?,
        note: reader.byte()?,
    })
}
