//! The system's list of MIDI devices, read again when it may have changed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::backend;
use crate::id::{Device, DeviceId, Direction};
use crate::{ApiError, MidiApi};

/// The list of the computer's MIDI devices, on the main thread.
///
/// [`new`](Self::new) reads the list, and [`tick`](Self::tick) reads it
/// again when it may have changed and returns what came and went. Once the
/// system's notification marks the list as changed, from a thread of its
/// own, the tick reads it half a second later, then one, two and four
/// seconds after each read, because a system's list can lag behind its
/// notification. Without notifications, the tick reads it every two seconds.
///
/// A list is read through one [`MidiApi`] for its whole life, and
/// [`api`](Self::api) returns that API.
///
/// It stays on the thread that made it, on every system.
///
/// Open: only WinMM, Windows MIDI Services, ALSA and CoreMIDI are built, so
/// elsewhere the list is empty.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::Devices;
///
/// let mut devices = Devices::new();
/// for device in devices.inputs() {
///     println!("{}", device.name());
/// }
/// // Once per tick of the app's main thread.
/// let changes = devices.tick();
/// for device in &changes.added {
///     println!("came: {}", device.name());
/// }
/// ```
#[derive(Debug)]
pub struct Devices {
    list: Vec<Device>,
    /// Set from the system's thread when the list may have changed.
    marked: Arc<AtomicBool>,
    /// Reads the list, and keeps the notifications that set `marked`
    /// coming, or `None` where the crate has no backend for this system.
    reader: Option<backend::Reader>,
    looks: Looks,
    _thread: crate::OnItsThread,
}

/// The devices that came and went between two reads of the list.
///
/// # Examples
///
/// ```
/// use hapto_midi_devices::Devices;
///
/// let mut devices = Devices::new();
/// let changes = devices.tick();
/// for device in &changes.added {
///     println!("came: {}", device.name());
/// }
/// for device in &changes.removed {
///     println!("went: {}", device.name());
/// }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Changes {
    /// The devices that came, in the system's order.
    pub added: Vec<Device>,
    /// The devices that went, in the list's order.
    pub removed: Vec<Device>,
}

impl Changes {
    /// Returns whether nothing came or went.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty()
    }
}

impl Default for Devices {
    fn default() -> Self {
        Devices::new()
    }
}

impl Devices {
    /// Reads the system's list through the best API that the computer has,
    /// and starts watching it.
    ///
    /// - On Windows, that is Windows MIDI Services where
    ///   [`with_api`](Self::with_api) can read through it, outside its Hybrid
    ///   mode, and WinMM otherwise.
    /// - On Linux, it is ALSA's sequencer.
    /// - On macOS, it is CoreMIDI.
    ///
    /// The first list in a process that reads through Windows MIDI Services
    /// waits for the service to list its devices, which takes about a third
    /// of a second, or about a second if the service has to start. If the
    /// service fails, or hasn't listed them after three seconds, the list
    /// reads through WinMM instead.
    ///
    /// Thread: main.
    pub fn new() -> Devices {
        let marked = Arc::new(AtomicBool::new(false));
        let reader = backend::Reader::new(Arc::clone(&marked));
        Devices::reading(reader, marked)
    }

    /// Reads the system's list through `api` and starts watching it.
    ///
    /// Windows MIDI Services opens when all of these hold:
    ///
    /// - Windows is Windows 11 25H2 or later.
    /// - Windows has the service's API, or Microsoft's
    ///   `Windows.Devices.Midi2.dll` is beside the app's EXE.
    /// - Windows MIDI Services isn't set to its Legacy mode, and the service
    ///   isn't turned off.
    ///
    /// In Windows MIDI Services' Hybrid mode, the list holds the devices on the
    /// service's own MIDI 2.0 driver, and not those on MIDI 1.0 drivers, which
    /// only WinMM reaches. Windows' own MIDI 1.0 class driver is one of those,
    /// so a class-compliant keyboard isn't in the list.
    ///
    /// The first list in a process through Windows MIDI Services waits for the
    /// service to list its devices, as [`new`](Self::new) describes.
    ///
    /// Thread: main.
    ///
    /// # Errors
    ///
    /// Returns why the computer can't reach devices through `api`, such as
    /// [`ApiError::NotOnThisSystem`] for another system's API.
    ///
    /// # Examples
    ///
    /// An app that keeps to WinMM where Windows MIDI Services is available,
    /// and reads through the best API on other systems:
    ///
    /// ```
    /// use hapto_midi_devices::{Devices, MidiApi};
    ///
    /// let devices = Devices::with_api(MidiApi::Winmm).unwrap_or_default();
    /// ```
    pub fn with_api(api: MidiApi) -> Result<Devices, ApiError> {
        let marked = Arc::new(AtomicBool::new(false));
        let reader = backend::Reader::with_api(api, Arc::clone(&marked))?;
        Ok(Devices::reading(Some(reader), marked))
    }

    fn reading(reader: Option<backend::Reader>, marked: Arc<AtomicBool>) -> Devices {
        Devices {
            list: reader.as_ref().map_or_else(Vec::new, backend::Reader::list),
            marked,
            looks: Looks::new(reader.as_ref().is_some_and(backend::Reader::is_watched)),
            reader,
            _thread: crate::OnItsThread::default(),
        }
    }

    /// Returns the API that the list is read through, or `None` where the
    /// crate has no backend for this system.
    pub fn api(&self) -> Option<MidiApi> {
        self.reader.as_ref().map(backend::Reader::api)
    }

    /// Returns every device, inputs then outputs, each in the system's order.
    pub fn all(&self) -> &[Device] {
        &self.list
    }

    /// Returns the devices that send MIDI.
    pub fn inputs(&self) -> impl Iterator<Item = &Device> {
        self.of(Direction::Input)
    }

    /// Returns the devices that take MIDI.
    pub fn outputs(&self) -> impl Iterator<Item = &Device> {
        self.of(Direction::Output)
    }

    fn of(&self, direction: Direction) -> impl Iterator<Item = &Device> {
        self.list
            .iter()
            .filter(move |device| device.direction() == direction)
    }

    /// Returns the device that `id` names, if the list has it.
    pub fn get(&self, id: &DeviceId) -> Option<&Device> {
        self.list.iter().find(|device| device.id() == id)
    }

    /// Reads the list again if it may have changed and a read is due, and
    /// returns what came and went.
    ///
    /// Call it once per tick.
    ///
    /// Thread: main.
    pub fn tick(&mut self) -> Changes {
        let now = std::time::Instant::now();
        if self.marked.swap(false, Ordering::Acquire) {
            self.looks.marked(now);
        }
        if self.looks.due(now) {
            self.rescan()
        } else {
            Changes::default()
        }
    }

    /// Reads the list now, whether or not it may have changed, and returns
    /// what came and went since the last read. Call it when a person asks
    /// for a rescan.
    ///
    /// Through WinMM, a read that a driver holds up returns no changes after a
    /// second, or after ten once a driver has been that slow, and a later
    /// [`tick`](Self::tick) returns them.
    ///
    /// Thread: main.
    pub fn rescan(&mut self) -> Changes {
        let list = self
            .reader
            .as_ref()
            .map_or_else(Vec::new, backend::Reader::list);
        let changes = changed(&self.list, &list);
        self.list = list;
        changes
    }
}

/// Returns what came and went from `old` to `new`, by id.
fn changed(old: &[Device], new: &[Device]) -> Changes {
    let has = |list: &[Device], device: &Device| list.iter().any(|d| d.id() == device.id());
    Changes {
        added: new.iter().filter(|d| !has(old, d)).cloned().collect(),
        removed: old.iter().filter(|d| !has(new, d)).cloned().collect(),
    }
}

/// When the list is next read. Each read is a look.
#[derive(Debug)]
struct Looks {
    /// The next look, if one is due.
    next: Option<std::time::Instant>,
    /// The wait from the next look to the one after.
    wait: Duration,
    /// The looks left after the next.
    left: u8,
    /// Whether the system sends notifications. Without them, a look is due
    /// every two seconds.
    told: bool,
}

/// The wait before a notification's first look.
const FIRST: Duration = Duration::from_millis(500);
/// The looks that a notification brings.
const LOOKS: u8 = 4;
/// How often the list is read without notifications.
const POLL: Duration = Duration::from_secs(2);

impl Looks {
    fn new(told: bool) -> Looks {
        Looks {
            next: None,
            wait: FIRST,
            left: 0,
            told,
        }
    }

    /// Schedules four looks after a notification at `now`, the first half a
    /// second later, or sooner if one is due sooner, and each wait twice the
    /// last. So notifications that keep coming don't put the look off.
    fn marked(&mut self, now: std::time::Instant) {
        let first = now + FIRST;
        self.next = Some(self.next.map_or(first, |next| next.min(first)));
        self.wait = FIRST;
        self.left = LOOKS - 1;
    }

    /// Returns whether a look is due by `now`, counting it if so.
    fn due(&mut self, now: std::time::Instant) -> bool {
        match self.next {
            None => {
                if !self.told {
                    self.next = Some(now + POLL);
                }
                false
            }
            Some(next) if now < next => false,
            Some(_) => {
                self.next = if self.left > 0 {
                    self.left -= 1;
                    self.wait *= 2;
                    Some(now + self.wait)
                } else if self.told {
                    None
                } else {
                    Some(now + POLL)
                };
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::named;

    #[test]
    fn a_device_that_came_and_one_that_went_are_told_apart_by_id() {
        let list = |names: [&str; 2]| -> Vec<Device> {
            let entries = names.map(|name| (name.to_owned(), name.to_owned(), ()));
            named(Direction::Input, entries)
                .into_iter()
                .map(|(device, ())| device)
                .collect()
        };
        let old = list(["Keys", "Pads"]);
        let new = list(["Pads", "Drums"]);
        let changes = changed(&old, &new);
        let names = |list: &[Device]| list.iter().map(|d| d.name().to_owned()).collect::<Vec<_>>();
        assert_eq!(names(&changes.added), ["Drums"]);
        assert_eq!(names(&changes.removed), ["Keys"]);
        assert!(changed(&new, &new).is_empty());
    }

    #[test]
    fn a_notice_brings_four_looks_each_wait_twice_the_last() {
        let start = std::time::Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        let mut looks = Looks::new(true);
        assert!(!looks.due(at(10_000)), "nothing marked, nothing due");
        looks.marked(start);
        let mut seen = Vec::new();
        for millis in (0..10_000).step_by(50) {
            if looks.due(at(millis)) {
                seen.push(millis);
            }
        }
        // Half a second, then one, two and four seconds after each look.
        assert_eq!(seen, [500, 1500, 3500, 7500]);
    }

    #[test]
    fn notices_that_keep_coming_do_not_put_the_look_off() {
        let start = std::time::Instant::now();
        let mut looks = Looks::new(true);
        let mut seen = Vec::new();
        // Another program makes and drops a port ten times a second.
        for millis in (0..=2_000).step_by(100) {
            let now = start + Duration::from_millis(millis);
            looks.marked(now);
            if looks.due(now) {
                seen.push(millis);
            }
        }
        assert_eq!(seen, [500, 1100, 1700]);
    }

    #[test]
    fn with_no_notice_the_list_is_read_every_two_seconds() {
        let start = std::time::Instant::now();
        let mut looks = Looks::new(false);
        let due: Vec<u64> = (0..=60)
            .map(|tenth| tenth * 100)
            .filter(|&millis| looks.due(start + Duration::from_millis(millis)))
            .collect();
        assert_eq!(due, [2000, 4000, 6000]);
    }
}
