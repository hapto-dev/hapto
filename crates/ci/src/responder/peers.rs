//! The initiators that a responder knows, and what each announced.

use alloc::vec::Vec;

use crate::{Body, Categories, Discovery, Message, Muid};

/// How many initiators a responder keeps, with what each announced.
const PEERS: usize = 32;

/// The largest SysEx that the responder assumes of an initiator that has sent
/// it neither a Discovery nor a Reply to Discovery. MIDI-CI asks an initiator
/// of Profile Configuration to take at least this, and the responder replies
/// to nothing else that is as large.
const UNKNOWN_PEER: usize = 512;

/// The MIDI-CI version that added Profile Details.
const DETAILS_VERSION: u8 = 0x02;

/// An initiator, and what it announced in a Discovery, or in its reply to the
/// responder's own. Either device may send inquiries after a Discovery and
/// its reply, so a device that only replied is an initiator too.
#[derive(Clone, Copy, Debug)]
struct Peer {
    muid: Muid,
    max_sysex: u32,
    /// Whether it announced Profile Configuration, in a version of MIDI-CI
    /// that has Profile Details, from a MUID that a device may have.
    details: bool,
    /// Whether it sent a Discovery. One that only replied never takes the
    /// place of one that did.
    discovers: bool,
}

/// The initiators that sent a Discovery or a Reply to Discovery, the one that
/// sent it longest ago first.
#[derive(Debug, Default)]
pub(super) struct Peers(Vec<Peer>);

impl Peers {
    /// Keeps what an initiator announced in `message`, a Discovery or a Reply
    /// to Discovery that carries `theirs`.
    ///
    /// When there are too many initiators, it forgets the one that replied
    /// longest ago without a Discovery of its own, or else the one whose
    /// Discovery came longest ago. A Reply to Discovery changes nothing about
    /// an initiator that sent a Discovery, and is itself forgotten when every
    /// place is taken by one that did. So the replies to the responder's own
    /// Discovery, which every device on the port sends, never push such an
    /// initiator out.
    pub(super) fn remember(&mut self, message: &Message<'_>, theirs: &Discovery) {
        let muid = message.source;
        let peer = Peer {
            muid,
            max_sysex: theirs.max_sysex,
            details: message.version >= DETAILS_VERSION
                && theirs.categories.contains(Categories::PROFILES)
                && !muid.is_reserved(),
            discovers: matches!(message.body, Body::Discovery(_)),
        };
        let sent_one = |known: &Peer| known.muid == muid && known.discovers;
        if !peer.discovers && self.0.iter().any(sent_one) {
            return;
        }
        self.forget(muid);
        if self.0.len() >= PEERS {
            match self.0.iter().position(|known| !known.discovers) {
                Some(replied) => {
                    self.0.remove(replied);
                }
                None if peer.discovers => {
                    self.0.remove(0);
                }
                None => return,
            }
        }
        self.0.push(peer);
    }

    /// Forgets the initiator at `muid`.
    pub(super) fn forget(&mut self, muid: Muid) {
        self.0.retain(|peer| peer.muid != muid);
    }

    /// Returns whether an initiator has `muid`.
    pub(super) fn has(&self, muid: Muid) -> bool {
        self.0.iter().any(|peer| peer.muid == muid)
    }

    /// Returns the largest SysEx that the initiator at `muid` takes, in bytes
    /// with its `F0` and `F7`.
    pub(super) fn max_sysex(&self, muid: Muid) -> usize {
        // MIDI-CI lets no device take less than 128 bytes.
        self.0
            .iter()
            .find(|peer| peer.muid == muid)
            .map_or(UNKNOWN_PEER, |peer| {
                usize::try_from(peer.max_sysex.max(128)).unwrap_or(usize::MAX)
            })
    }

    /// Returns the MUID of each initiator that gets details that change
    /// without an inquiry.
    pub(super) fn with_details(&self) -> impl Iterator<Item = Muid> {
        self.0
            .iter()
            .filter(|peer| peer.details)
            .map(|peer| peer.muid)
    }
}
