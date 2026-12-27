//! The WinMM backend, which opens Windows' MIDI 1.0 devices through the API
//! that every Windows has.

mod input;
mod output;
mod reads;
#[cfg(test)]
mod tests;
mod watch;

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use windows::Win32::Media::Audio::{
    HMIDIIN, HMIDIOUT, MIDIINCAPSW, MIDIOUTCAPSW, midiInGetDevCapsW, midiInGetNumDevs,
    midiInMessage, midiOutGetDevCapsW, midiOutGetNumDevs, midiOutMessage,
};
use windows::Win32::Media::MMSYSERR_NOERROR;
use windows::Win32::Media::Multimedia::{DRV_QUERYDEVICEINTERFACE, DRV_QUERYDEVICEINTERFACESIZE};

pub(crate) use input::Input;
pub(crate) use output::Output;
use reads::Reads;
use watch::Watch;

use crate::error::OpenError;
use crate::id::{Device, DeviceId, Direction, Places};

/// How many times a buffer's unprepare is tried again while the driver says
/// that it is still busy with the buffer, so a driver that stays busy holds
/// a close or an output's thread up for a bounded time and not for good.
///
/// This number, [`CLOSE_TRIES`] and [`RETRY_WAIT`] are JUCE's, taken
/// untested.
const UNPREPARE_TRIES: u32 = 10;
/// How many times a device's close is tried again while the driver says that
/// it is still busy, bounded for the same reason.
const CLOSE_TRIES: u32 = 5;
/// The wait before each try again.
const RETRY_WAIT: Duration = Duration::from_millis(20);

/// The longest device interface path that is read, in UTF-16 units.
///
/// The driver reports the path's length, and the bound keeps a wrong report
/// from asking for a large buffer. The number is JUCE's, taken untested.
const PATH_UNITS: usize = 512;

/// WinMM's list, and the watch that marks it when it may have changed.
#[derive(Debug)]
pub(crate) struct Reader {
    /// Keeps the system's notifications coming, or `None` if they couldn't
    /// be registered.
    watch: Option<Watch>,
    /// The mark that has the list read again.
    marked: Arc<AtomicBool>,
    /// The list as last read, or `None` before a read has ended in time.
    last: RefCell<Option<Vec<Device>>>,
}

/// Every read of WinMM's devices, for a list or an open.
static READS: Reads = Reads::new();
/// How long the first read of a list may take. The system's MIDI service may
/// have to start for it, which takes about a second.
const FIRST_READ: Duration = Duration::from_secs(3);
/// How long any later read may take. One takes about 2 ms with 20 devices.
const LATER_READ: Duration = Duration::from_secs(1);

impl Reader {
    pub(crate) fn new(marked: Arc<AtomicBool>) -> Reader {
        Reader {
            watch: Watch::new(Arc::clone(&marked)),
            marked,
            last: RefCell::default(),
        }
    }

    /// Reads the list, or returns the last one if a driver holds the read up,
    /// and marks the list then, so that it is read again later.
    pub(crate) fn list(&self) -> Vec<Device> {
        let mut last = self.last.borrow_mut();
        let wait = if last.is_none() {
            FIRST_READ
        } else {
            LATER_READ
        };
        match READS.within(wait, list) {
            Some(list) => *last = Some(list),
            None => self.marked.store(true, Ordering::Release),
        }
        last.clone().unwrap_or_default()
    }

    pub(crate) fn is_watched(&self) -> bool {
        self.watch.is_some()
    }
}

/// Returns every device, inputs first, each in WinMM's order.
fn list() -> Vec<Device> {
    let mut devices: Vec<Device> = listed(Direction::Input)
        .into_iter()
        .map(|(device, _)| device)
        .collect();
    devices.extend(
        listed(Direction::Output)
            .into_iter()
            .map(|(device, _)| device),
    );
    devices
}

/// Returns the devices of `direction`, each with its current WinMM index.
fn listed(direction: Direction) -> Vec<(Device, u32)> {
    static INPUTS: Mutex<Places<Port>> = Mutex::new(Places::new());
    static OUTPUTS: Mutex<Places<Port>> = Mutex::new(Places::new());
    let places = match direction {
        Direction::Input => &INPUTS,
        Direction::Output => &OUTPUTS,
    };
    // Taken before the list is read, so an older read never frees the place of
    // a port that came after it.
    let mut places = places.lock().unwrap_or_else(PoisonError::into_inner);
    let count = match direction {
        // SAFETY: the call takes no arguments and only counts.
        Direction::Input => unsafe { midiInGetNumDevs() },
        // SAFETY: as for the inputs.
        Direction::Output => unsafe { midiOutGetNumDevs() },
    };
    let mut entries = Vec::new();
    for index in 0..count {
        let Some(name) = name(direction, index) else {
            continue;
        };
        // A device with no interface path, such as the system's software
        // synth, is keyed by its name, marked so that no name can be taken for
        // the key of another kind of device.
        let key = interface(direction, index)
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| format!("name:{name}"));
        entries.push((name, key, index));
    }
    placed(direction, entries, &mut places)
}

/// What tells apart the ports that share a key, as those of one device share
/// its interface path: the port's name, and how many before it have that name.
type Port = (String, usize);

/// Returns a device for each `(name, key, index)` in `entries`, with its index.
/// `places` keeps each port's place among those with its key, so a port keeps
/// its id when its device turns another port off.
fn placed(
    direction: Direction,
    entries: Vec<(String, String, u32)>,
    places: &mut Places<Port>,
) -> Vec<(Device, u32)> {
    let mut ports: Vec<(String, Port)> = Vec::new();
    for (name, key, _) in &entries {
        let is_twin = |(of, (named, _)): &&(String, Port)| of == key && named == name;
        let twins = ports.iter().filter(is_twin).count();
        ports.push((key.clone(), (name.clone(), twins)));
    }
    places.keep(|key, port| ports.iter().any(|(of, listed)| of == key && listed == port));
    entries
        .into_iter()
        .zip(ports)
        .map(|((name, _, index), (key, port))| {
            let id = DeviceId::new(direction, &key, places.place(&key, port));
            (Device::new(id, name, direction), index)
        })
        .collect()
}

/// Returns the current WinMM index of the device of `direction` that `id`
/// names.
///
/// It reads the list again, because an index moves when a device comes or
/// goes. While a driver holds the read up, it finds no device, so none opens.
/// The open would wait behind the same driver.
pub(crate) fn index_of(direction: Direction, id: &DeviceId) -> Option<u32> {
    READS
        .within(LATER_READ, move || listed(direction))?
        .into_iter()
        .find(|(device, _)| device.id() == id)
        .map(|(_, index)| index)
}

/// Returns the device's name as WinMM gives it, at most 31 characters.
fn name(direction: Direction, index: u32) -> Option<String> {
    let id = index as usize;
    match direction {
        Direction::Input => {
            let mut caps = MIDIINCAPSW::default();
            let size = size_of::<MIDIINCAPSW>() as u32;
            // SAFETY: `caps` is a MIDIINCAPSW for the call to fill, and
            // `size` is its size.
            let result = unsafe { midiInGetDevCapsW(id, &raw mut caps, size) };
            // A copy, because the struct is packed and its fields can't be
            // borrowed.
            let units = caps.szPname;
            (result == MMSYSERR_NOERROR).then(|| text(&units))
        }
        Direction::Output => {
            let mut caps = MIDIOUTCAPSW::default();
            let size = size_of::<MIDIOUTCAPSW>() as u32;
            // SAFETY: as for an input's.
            let result = unsafe { midiOutGetDevCapsW(id, &raw mut caps, size) };
            let units = caps.szPname;
            (result == MMSYSERR_NOERROR).then(|| text(&units))
        }
    }
}

/// Returns the device's interface path, which stays while the device is
/// plugged in where it is, or an empty string if it has none.
fn interface(direction: Direction, index: u32) -> Option<String> {
    // For these two messages, WinMM takes the device's index for the handle,
    // as DRV_QUERYDEVICEINTERFACE's docs say.
    let device = std::ptr::without_provenance_mut::<c_void>(index as usize);
    let query = |message: u32, first: usize, second: usize| -> u32 {
        match direction {
            // SAFETY: `first` is the address of a u32 for the size query, or
            // of a buffer of `second` bytes for the path, as each message
            // requires.
            Direction::Input => unsafe {
                midiInMessage(Some(HMIDIIN(device)), message, Some(first), Some(second))
            },
            // SAFETY: as for an input.
            Direction::Output => unsafe {
                midiOutMessage(Some(HMIDIOUT(device)), message, Some(first), Some(second))
            },
        }
    };
    let mut bytes: u32 = 0;
    if query(DRV_QUERYDEVICEINTERFACESIZE, (&raw mut bytes) as usize, 0) != MMSYSERR_NOERROR {
        return None;
    }
    let units = (bytes as usize / 2).min(PATH_UNITS);
    if units == 0 {
        return Some(String::new());
    }
    let mut path = vec![0_u16; units];
    let asked = query(
        DRV_QUERYDEVICEINTERFACE,
        path.as_mut_ptr() as usize,
        units * 2,
    );
    (asked == MMSYSERR_NOERROR).then(|| text(&path))
}

/// Decodes UTF-16 up to the first NUL.
fn text(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(units.get(..end).unwrap_or(units))
}

/// How many more times a call that returns `MIDIERR_STILLPLAYING` can wait
/// and retry.
///
/// Calls made in turn can share one budget.
struct Waits(u32);

impl Waits {
    /// Calls `call`, waiting and retrying while it returns
    /// `MIDIERR_STILLPLAYING` and the budget lasts, and returns whether it
    /// succeeded.
    fn retry(&mut self, mut call: impl FnMut() -> u32) -> bool {
        loop {
            match call() {
                MMSYSERR_NOERROR => return true,
                windows::Win32::Media::Audio::MIDIERR_STILLPLAYING if self.0 > 0 => {
                    self.0 = self.0.saturating_sub(1);
                    std::thread::sleep(RETRY_WAIT);
                }
                _ => return false,
            }
        }
    }
}

/// Returns `Ok` if `code`, a WinMM result, means success, or else the error
/// that it means.
fn check(code: u32) -> Result<(), OpenError> {
    if code == MMSYSERR_NOERROR {
        Ok(())
    } else {
        Err(refusal(code))
    }
}

/// Returns the error that a WinMM error code means.
fn refusal(code: u32) -> OpenError {
    use windows::Win32::Media::{
        MMSYSERR_ALLOCATED, MMSYSERR_BADDEVICEID, MMSYSERR_NODRIVER, MMSYSERR_NOMEM,
    };
    match code {
        MMSYSERR_ALLOCATED => OpenError::InUse,
        // Windows answers the second for a device that left once it was open.
        MMSYSERR_BADDEVICEID | MMSYSERR_NODRIVER => OpenError::Gone,
        MMSYSERR_NOMEM => OpenError::NoMemory,
        other => OpenError::System(other),
    }
}
