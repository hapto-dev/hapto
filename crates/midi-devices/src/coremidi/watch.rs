//! CoreMIDI's change notifications. Each one adds to the count of changes
//! that an open device checks, and marks the list of each running watch for
//! the next tick.
//!
//! They may never come. CoreMIDI delivers them on the run loop of the thread
//! that made the process's first client, which may be another library's that
//! runs none, and it sends none once its server has ended. So the list is
//! also read on a timer, and each read counts as a change.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use objc2_core_midi::MIDINotificationMessageID;

use super::client;
use crate::marks::{Mark, Marks};

/// How many times the list may have changed.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// The lists that CoreMIDI's notifications mark.
static LISTS: Marks = Marks::new();

/// Returns how many times the list may have changed.
pub(super) fn changes() -> u64 {
    CHANGES.load(Ordering::Acquire)
}

/// Counts a read of the list, so each open device is looked up again.
pub(super) fn looked() {
    CHANGES.fetch_add(1, Ordering::AcqRel);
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
    /// Starts watching, setting `marked` at each notification.
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Watch {
        // The notifications start with the app's client.
        let _ = client::get();
        Watch {
            _mark: LISTS.add(marked),
        }
    }
}
