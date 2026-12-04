//! CoreMIDI's change notifications. Each one adds to the count of changes
//! that an open device checks, and marks the list of each running watch for
//! the next tick.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use objc2_core_midi::MIDINotificationMessageID;

use super::client;
use crate::marks::{Mark, Marks};

/// How many change notifications CoreMIDI has sent.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// The lists that CoreMIDI's notifications mark.
static LISTS: Marks = Marks::new();

/// Returns how many change notifications CoreMIDI has sent.
pub(super) fn changes() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

/// Counts `message` and marks every watch's list, if the message can mean
/// that the list changed.
pub(super) fn notified(message: MIDINotificationMessageID) {
    if !changes_list(message) {
        return;
    }
    CHANGES.fetch_add(1, Ordering::AcqRel);
    LISTS.mark_all();
}

/// Returns whether a notification can mean that the list changed. The others
/// are about thru connections, serial port owners and CoreMIDI's internal
/// start.
fn changes_list(message: MIDINotificationMessageID) -> bool {
    matches!(
        message,
        MIDINotificationMessageID::MsgSetupChanged
            | MIDINotificationMessageID::MsgObjectAdded
            | MIDINotificationMessageID::MsgObjectRemoved
            | MIDINotificationMessageID::MsgPropertyChanged
            | MIDINotificationMessageID::MsgIOError
    )
}

/// A watch that marks the device list for the next tick when CoreMIDI sends
/// a change notification.
///
/// It stops when it drops.
#[derive(Debug)]
pub(crate) struct Watch {
    _mark: Mark,
}

impl Watch {
    /// Starts watching, setting `marked` at each change, or returns `None`
    /// if the app has no client, so [`Devices`](crate::Devices) falls back to
    /// its timer.
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Option<Watch> {
        client::get().ok()?;
        Some(Watch {
            _mark: LISTS.add(marked),
        })
    }
}
