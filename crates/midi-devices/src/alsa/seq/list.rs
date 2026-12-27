//! The sequencer's list of ports, read client by client.

use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_int};
use std::ptr;
use std::sync::{Mutex, PoisonError};

use alsa_sys as sys;

use super::{Address, Caps, Client, Version, ump};

/// The type of a port that is a card's own socket.
const TYPE_HARDWARE: std::ffi::c_uint = 1 << 16;

/// One port in the sequencer's list.
#[derive(Debug, Clone)]
pub(crate) struct PortEntry {
    pub(crate) address: Address,
    pub(crate) client_name: String,
    pub(crate) name: String,
    /// The sound card that the client stands for, if any.
    pub(crate) card: Option<u32>,
    /// The number of the client's process.
    pub(crate) process: Option<u32>,
    pub(crate) caps: Caps,
    /// Whether the port is a card's own, and not a virtual card's, whose
    /// ports lead to other programs.
    pub(crate) is_hardware: bool,
    /// The client's MIDI version, or MIDI 1.0 if this alsa-lib has no UMP
    /// calls.
    pub(crate) version: Version,
}

impl Client {
    /// Returns every port of every client in the sequencer now, in its
    /// order.
    pub(crate) fn ports(&self) -> Vec<PortEntry> {
        let (Some(mut client), Some(mut port)) = (ClientInfo::new(), PortInfo::new()) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        while client.next(self) {
            let Some(number) = client.number() else {
                continue;
            };
            let (client_name, card, version) = (client.name(), client.card(), client.version());
            let process = client.process();
            port.start(number);
            while port.next(self) {
                let Some(place) = port.number() else {
                    continue;
                };
                entries.push(PortEntry {
                    address: Address {
                        client: number,
                        port: place,
                    },
                    client_name: client_name.clone(),
                    name: port.name(),
                    card,
                    process,
                    caps: port.caps(),
                    is_hardware: port.is_hardware(),
                    version,
                });
            }
        }
        entries
    }
}

/// Returns the string at `text`, or an empty one if it's null.
///
/// # Safety
///
/// `text` is null, or points at a string that alsa-lib keeps through the
/// call.
unsafe fn text(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: as the caller guarantees.
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

/// A client info from alsa-lib, moved through the list client by client and
/// freed when it drops.
struct ClientInfo(*mut sys::snd_seq_client_info_t);

impl ClientInfo {
    /// Creates an info before the list's first client.
    fn new() -> Option<ClientInfo> {
        let mut info = ptr::null_mut();
        // SAFETY: the call writes the pointer.
        if unsafe { sys::snd_seq_client_info_malloc(&raw mut info) } < 0 || info.is_null() {
            return None;
        }
        // SAFETY: the allocated info, and -1 places it before the first client.
        unsafe { sys::snd_seq_client_info_set_client(info, -1) };
        Some(ClientInfo(info))
    }

    /// Moves to the next client of `seq`, returning `false` past the last.
    fn next(&mut self, seq: &Client) -> bool {
        // SAFETY: the handle is open, and the call fills the info.
        unsafe { sys::snd_seq_query_next_client(seq.handle, self.0) >= 0 }
    }

    fn number(&self) -> Option<u8> {
        // SAFETY: the info, filled.
        u8::try_from(unsafe { sys::snd_seq_client_info_get_client(self.0) }).ok()
    }

    fn name(&self) -> String {
        // SAFETY: the info, filled, whose name lives as long as it does.
        unsafe { text(sys::snd_seq_client_info_get_name(self.0)) }
    }

    /// Returns the sound card that the client stands for, if any.
    fn card(&self) -> Option<u32> {
        // SAFETY: the info, filled.
        u32::try_from(unsafe { sys::snd_seq_client_info_get_card(self.0) }).ok()
    }

    /// Returns the number of the client's process, if it is a program.
    ///
    /// The sequencer gives the number of the thread that opened the client,
    /// which is the process's own only for its main thread. A thread that has
    /// ended no longer tells its process, so the first answer is kept.
    fn process(&self) -> Option<u32> {
        static PROCESSES: Mutex<BTreeMap<(Option<u8>, u32), u32>> = Mutex::new(BTreeMap::new());
        // SAFETY: the info, filled.
        let thread = u32::try_from(unsafe { sys::snd_seq_client_info_get_pid(self.0) }).ok()?;
        let mut processes = PROCESSES.lock().unwrap_or_else(PoisonError::into_inner);
        let process = processes.entry((self.number(), thread)).or_insert_with(|| {
            let status =
                std::fs::read_to_string(format!("/proc/{thread}/status")).unwrap_or_default();
            let process = status
                .lines()
                .find_map(|line| line.strip_prefix("Tgid:")?.trim().parse().ok());
            process.unwrap_or(thread)
        });
        Some(*process)
    }

    fn version(&self) -> Version {
        ump().map_or(Version::Legacy, |ump| {
            // SAFETY: the filled info, and alsa-lib's own function.
            Version::from_raw(unsafe { (ump.info_midi_version)(self.0) })
        })
    }
}

impl Drop for ClientInfo {
    fn drop(&mut self) {
        // SAFETY: the info made, freed once.
        unsafe { sys::snd_seq_client_info_free(self.0) };
    }
}

/// A port info from alsa-lib, moved through a client's ports one by one and
/// freed when it drops.
struct PortInfo(*mut sys::snd_seq_port_info_t);

impl PortInfo {
    fn new() -> Option<PortInfo> {
        let mut info = ptr::null_mut();
        // SAFETY: the call writes the pointer.
        (unsafe { sys::snd_seq_port_info_malloc(&raw mut info) } >= 0 && !info.is_null())
            .then_some(PortInfo(info))
    }

    /// Places the info before the first port of client `client`.
    fn start(&mut self, client: u8) {
        // SAFETY: the allocated info, and -1 places it before the client's
        // first port.
        unsafe {
            sys::snd_seq_port_info_set_client(self.0, c_int::from(client));
            sys::snd_seq_port_info_set_port(self.0, -1);
        }
    }

    /// Moves to the client's next port, returning `false` past the last.
    fn next(&mut self, seq: &Client) -> bool {
        // SAFETY: the handle is open, and the call fills the info.
        unsafe { sys::snd_seq_query_next_port(seq.handle, self.0) >= 0 }
    }

    fn number(&self) -> Option<u8> {
        // SAFETY: the info, filled.
        u8::try_from(unsafe { sys::snd_seq_port_info_get_port(self.0) }).ok()
    }

    fn name(&self) -> String {
        // SAFETY: the info, filled, whose name lives as long as it does.
        unsafe { text(sys::snd_seq_port_info_get_name(self.0)) }
    }

    fn is_hardware(&self) -> bool {
        // SAFETY: the info, filled.
        let kind = unsafe { sys::snd_seq_port_info_get_type(self.0) };
        kind & TYPE_HARDWARE != 0
    }

    fn caps(&self) -> Caps {
        // SAFETY: the info, filled.
        Caps(unsafe { sys::snd_seq_port_info_get_capability(self.0) })
    }
}

impl Drop for PortInfo {
    fn drop(&mut self) {
        // SAFETY: the info made, freed once.
        unsafe { sys::snd_seq_port_info_free(self.0) };
    }
}
