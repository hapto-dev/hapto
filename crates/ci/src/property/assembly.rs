//! Joining the chunks of one Property Exchange message (MIDI-CI section
//! 8.3), for the responder, the initiator and the conformance suite.

use alloc::vec::Vec;

use crate::PropertyChunk;

/// What a chunk did to a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// More chunks follow.
    More,
    /// The message is whole.
    Whole,
    /// The sender ended the message early, because its data is bad or
    /// unknown, with a last chunk numbered 0.
    Incomplete,
    /// The chunk isn't the next one, which can't be recovered from.
    OutOfSequence,
}

/// One message whose chunks are being joined.
#[derive(Clone, Debug)]
pub(crate) struct Assembly {
    /// The header, from the first chunk.
    pub(crate) header: Vec<u8>,
    /// The data, as far as it came and the cap allows.
    pub(crate) data: Vec<u8>,
    /// The number of the last chunk that came.
    pub(crate) last: u16,
    /// The data past this many bytes is dropped.
    cap: usize,
    /// Whether data was dropped at the cap.
    pub(crate) too_large: bool,
}

impl Assembly {
    /// Starts a message with its first chunk, keeping at most `cap` bytes of
    /// its data. Returns `None` for a chunk that isn't the first, numbered 1,
    /// or the only one with bad data, numbered 0.
    pub(crate) fn start(chunk: &PropertyChunk<'_>, cap: usize) -> Option<(Assembly, Step)> {
        let mut assembly = Assembly {
            header: Vec::new(),
            data: Vec::new(),
            last: 0,
            cap,
            too_large: false,
        };
        let step = assembly.push(chunk);
        if step == Step::OutOfSequence {
            return None;
        }
        assembly.header = chunk.header.to_vec();
        Some((assembly, step))
    }

    /// Returns the most bytes of data that the message keeps.
    pub(crate) const fn cap(&self) -> usize {
        self.cap
    }

    /// Adds the next chunk.
    pub(crate) fn push(&mut self, chunk: &PropertyChunk<'_>) -> Step {
        let step = step(self.last, chunk);
        if step == Step::OutOfSequence {
            return step;
        }
        let room = self.cap.saturating_sub(self.data.len());
        if chunk.data.len() > room {
            self.too_large = true;
        }
        self.data
            .extend_from_slice(chunk.data.get(..room).unwrap_or(chunk.data));
        if step != Step::Incomplete {
            self.last = chunk.chunk;
        }
        step
    }
}

/// Returns what `chunk` does to a message whose last chunk so far is
/// numbered `last`, or 0 before its first, without keeping anything.
pub(crate) fn step(last: u16, chunk: &PropertyChunk<'_>) -> Step {
    if chunk.chunk == 0 {
        return Step::Incomplete;
    }
    if chunk.chunk != last.saturating_add(1) {
        return Step::OutOfSequence;
    }
    // A sender that doesn't know the count gives 0 until the last chunk,
    // and one that ends early gives the last chunk's number, so the message
    // is whole when the count matches the chunk.
    if chunk.chunks == chunk.chunk {
        Step::Whole
    } else {
        Step::More
    }
}
