//! The UMP Stream messages that an app's own endpoint reads and replies with,
//! as the UMP specification's section on them lays them out.
//!
//! Each message is one packet of four words, of message type 0xF, with a
//! form in the first word's bits 27 and 26 and a status in its bits 25 to
//! 16. Text, such as a name, spans as many packets as it needs, from a start
//! to an end.

use hapto_ump::MessageType;

use super::{BlockDirection, EndpointInfo, FunctionBlock};

/// The status of an Endpoint Discovery message.
const ENDPOINT_DISCOVERY: u16 = 0x000;
/// The status of an Endpoint Info Notification.
const ENDPOINT_INFO: u16 = 0x001;
/// The status of a Device Identity Notification.
const DEVICE_IDENTITY: u16 = 0x002;
/// The status of an Endpoint Name Notification.
const ENDPOINT_NAME: u16 = 0x003;
/// The status of a Product Instance Id Notification.
const PRODUCT_INSTANCE_ID: u16 = 0x004;
/// The status of a Stream Configuration Request.
const CONFIGURATION_REQUEST: u16 = 0x005;
/// The status of a Stream Configuration Notification.
const CONFIGURATION: u16 = 0x006;
/// The status of a Function Block Discovery message.
const BLOCK_DISCOVERY: u16 = 0x010;
/// The status of a Function Block Info Notification.
const BLOCK_INFO: u16 = 0x011;
/// The status of a Function Block Name Notification.
const BLOCK_NAME: u16 = 0x012;

/// The UMP version that the endpoint declares, 1.1, as the first word's low
/// half holds it.
const UMP_VERSION: u32 = 0x0101;

/// The MIDI 2.0 Protocol's number in a Stream Configuration message.
const MIDI_2: u32 = 0x02;

/// The function block number that asks for every block.
const EVERY_BLOCK: u8 = 0xFF;

/// A packet's form: whole, or one part of a message that spans several.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Complete = 0,
    Start = 1,
    Continue = 2,
    End = 3,
}

/// Returns the first word of a stream message of `status` in `form`.
fn head(form: Form, status: u16) -> u32 {
    0xF000_0000 | (form as u32) << 26 | u32::from(status & 0x3FF) << 16
}

/// Returns whether the packet whose first word is `first` is a UMP Stream
/// message.
pub(crate) fn is_stream(first: u32) -> bool {
    MessageType::of(first) == MessageType::STREAM
}

/// A request that the endpoint replies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    /// An Endpoint Discovery message, with the bits of the notifications
    /// that it asks for.
    Endpoint { filter: u8 },
    /// A Stream Configuration Request, which a Stream Configuration
    /// Notification answers.
    Configuration,
    /// A Function Block Discovery message, for one block or for
    /// [`EVERY_BLOCK`], with the bits of the notifications that it asks for.
    Blocks { block: u8, filter: u8 },
}

impl Request {
    /// Returns the request in the packet `words`, or `None` for a packet that
    /// is no request, such as a notification.
    fn read(words: [u32; 4]) -> Option<Request> {
        let [first, second, ..] = words;
        if !is_stream(first) || first >> 26 & 0b11 != Form::Complete as u32 {
            return None;
        }
        let [_, _, high, low] = first.to_be_bytes();
        match (first >> 16 & 0x3FF) as u16 {
            ENDPOINT_DISCOVERY => Some(Request::Endpoint {
                filter: second.to_be_bytes()[3],
            }),
            CONFIGURATION_REQUEST => Some(Request::Configuration),
            BLOCK_DISCOVERY => Some(Request::Blocks {
                block: high,
                filter: low,
            }),
            _ => None,
        }
    }
}

/// The bits of an Endpoint Discovery's filter, each for one notification.
mod endpoint_filter {
    pub(super) const INFO: u8 = 0x01;
    pub(super) const IDENTITY: u8 = 0x02;
    pub(super) const NAME: u8 = 0x04;
    pub(super) const PRODUCT_INSTANCE_ID: u8 = 0x08;
    pub(super) const CONFIGURATION: u8 = 0x10;
}

/// The bits of a Function Block Discovery's filter.
mod block_filter {
    pub(super) const INFO: u8 = 0x01;
    pub(super) const NAME: u8 = 0x02;
}

/// The packets that an endpoint replies with, built once from what it
/// declares, so a reply allocates nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Replies {
    info: [u32; 4],
    identity: [u32; 4],
    name: Vec<[u32; 4]>,
    product_instance_id: Vec<[u32; 4]>,
    configuration: [u32; 4],
    /// Each block's Function Block Info Notification and its name's packets.
    blocks: Vec<([u32; 4], Vec<[u32; 4]>)>,
}

impl Replies {
    /// Returns the replies of the endpoint that `info` declares.
    pub(crate) fn new(info: &EndpointInfo) -> Replies {
        let count = u32::try_from(info.blocks.len()).unwrap_or(0).min(0x7F);
        // Static blocks, their count, and the MIDI 2.0 Protocol alone, with
        // no jitter-reduction timestamps.
        let capabilities = 1 << 31 | count << 24 | 1 << 9;
        let identity = &info.identity;
        let [m1, m2, m3] = identity.manufacturer;
        let seven = |value: u16| [(value & 0x7F) as u8, (value >> 7 & 0x7F) as u8];
        let [family_lsb, family_msb] = seven(identity.family);
        let [model_lsb, model_msb] = seven(identity.model);
        Replies {
            info: [
                head(Form::Complete, ENDPOINT_INFO) | UMP_VERSION,
                capabilities,
                0,
                0,
            ],
            identity: [
                head(Form::Complete, DEVICE_IDENTITY),
                u32::from_be_bytes([0, m1, m2, m3]),
                u32::from_be_bytes([family_lsb, family_msb, model_lsb, model_msb]),
                u32::from_be_bytes(identity.revision),
            ],
            name: text(ENDPOINT_NAME, None, info.name.as_bytes()),
            product_instance_id: text(
                PRODUCT_INSTANCE_ID,
                None,
                info.product_instance_id.as_bytes(),
            ),
            configuration: [head(Form::Complete, CONFIGURATION) | MIDI_2 << 8, 0, 0, 0],
            blocks: (0_u8..)
                .zip(&info.blocks)
                .map(|(number, block)| {
                    let name = text(BLOCK_NAME, Some(number), block.name.as_bytes());
                    (block_info(number, block), name)
                })
                .collect(),
        }
    }

    /// Calls `send` with each packet that replies to the packet `words`, in
    /// order. A packet that is no request, or a request for a block that the
    /// endpoint doesn't have, gets no reply.
    pub(crate) fn answer(&self, words: [u32; 4], mut send: impl FnMut([u32; 4])) {
        match Request::read(words) {
            Some(Request::Endpoint { filter }) => {
                let asks = |bit: u8| filter & bit != 0;
                if asks(endpoint_filter::INFO) {
                    send(self.info);
                }
                if asks(endpoint_filter::IDENTITY) {
                    send(self.identity);
                }
                if asks(endpoint_filter::NAME) {
                    self.name.iter().copied().for_each(&mut send);
                }
                if asks(endpoint_filter::PRODUCT_INSTANCE_ID) {
                    self.product_instance_id.iter().copied().for_each(&mut send);
                }
                if asks(endpoint_filter::CONFIGURATION) {
                    send(self.configuration);
                }
            }
            Some(Request::Configuration) => send(self.configuration),
            Some(Request::Blocks { block, filter }) => {
                let asked =
                    self.blocks.iter().enumerate().filter(|(number, _)| {
                        block == EVERY_BLOCK || usize::from(block) == *number
                    });
                for (_, (info, name)) in asked {
                    if filter & block_filter::INFO != 0 {
                        send(*info);
                    }
                    if filter & block_filter::NAME != 0 {
                        name.iter().copied().for_each(&mut send);
                    }
                }
            }
            None => {}
        }
    }
}

/// Returns the Function Block Info Notification of `block`, numbered
/// `number`.
fn block_info(number: u8, block: &FunctionBlock) -> [u32; 4] {
    // The hint is the block's own, which its check keeps within its
    // direction, so the two never contradict each other.
    let bits = |direction: BlockDirection| match direction {
        BlockDirection::Input => 0b01,
        BlockDirection::Output => 0b10,
        BlockDirection::Bidirectional => 0b11,
    };
    let (direction, hint) = (bits(block.direction), bits(block.ui_hint));
    // Active, never a MIDI 1.0 port, and no SysEx8 stream.
    let first = head(Form::Complete, BLOCK_INFO)
        | 1 << 15
        | u32::from(number & 0x7F) << 8
        | hint << 4
        | direction;
    let second = u32::from_be_bytes([block.first_group, block.groups, block.midi_ci_version, 0]);
    [first, second, 0, 0]
}

/// Returns the packets of a stream message of `status` that carries `text`,
/// after the byte `fixed` when the message has one, such as a function
/// block's number.
///
/// Each packet holds the bytes after its first two, and the last one ends
/// with zeros.
fn text(status: u16, fixed: Option<u8>, text: &[u8]) -> Vec<[u32; 4]> {
    let per_packet = 14 - usize::from(fixed.is_some());
    let chunks: Vec<&[u8]> = if text.is_empty() {
        vec![&[]]
    } else {
        text.chunks(per_packet).collect()
    };
    let last = chunks.len() - 1;
    chunks
        .iter()
        .enumerate()
        .map(|(index, chunk)| {
            let form = match (index, last) {
                (0, 0) => Form::Complete,
                (0, _) => Form::Start,
                (index, last) if index == last => Form::End,
                _ => Form::Continue,
            };
            let mut bytes = [0_u8; 16];
            bytes[..4].copy_from_slice(&head(form, status).to_be_bytes());
            let start = match fixed {
                Some(byte) => {
                    bytes[2] = byte;
                    3
                }
                None => 2,
            };
            bytes[start..start + chunk.len()].copy_from_slice(chunk);
            let word = |at: usize| {
                u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
            };
            [word(0), word(4), word(8), word(12)]
        })
        .collect()
}
