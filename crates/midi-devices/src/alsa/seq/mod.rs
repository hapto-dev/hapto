//! A sequencer client of the app's own, wrapped so that the rest of the
//! backend calls alsa-lib safely.
//!
//! - The client is here.
//! - `event` reads and sends its events.
//! - `list` reads the list of ports.
//! - `ump` looks up the UMP calls.

mod event;
mod list;
mod ump;

use std::ffi::{CStr, CString, c_int, c_uint};
use std::ops::BitOr;
use std::ptr;
use std::sync::OnceLock;

use alsa_sys as sys;

pub(super) use event::{Incoming, Parser, SendError};
pub(super) use list::PortEntry;

use crate::error::OpenError;
use crate::id::Direction;
use ump::{Ump, ump};

// The header's macros, which the bindings leave out.
const OPEN_OUTPUT: c_int = 1;
const OPEN_INPUT: c_int = 2;
const NONBLOCK: c_int = 1;
const TYPE_MIDI_GENERIC: c_uint = 1 << 1;
const TYPE_APPLICATION: c_uint = 1 << 20;

/// The System client, which every kernel has.
pub(super) const SYSTEM: u8 = 0;
/// The System client's port that announces every client and port that
/// comes, goes or changes.
pub(super) const ANNOUNCE: Address = Address {
    client: SYSTEM,
    port: 1,
};

/// The most events that the kernel lets a client hold unread. A SysEx takes
/// one event's room for each 28 bytes.
const ROOM: usize = 2000;

/// A port's place in the sequencer: its client's number and its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Address {
    pub(super) client: u8,
    pub(super) port: u8,
}

impl From<sys::snd_seq_addr> for Address {
    fn from(address: sys::snd_seq_addr) -> Address {
        Address {
            client: address.client,
            port: address.port,
        }
    }
}

impl From<Address> for sys::snd_seq_addr {
    fn from(address: Address) -> sys::snd_seq_addr {
        sys::snd_seq_addr {
            client: address.client,
            port: address.port,
        }
    }
}

/// What a port lets other apps do with it: the sequencer's capability
/// bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Caps(c_uint);

impl Caps {
    pub(super) const READ: Caps = Caps(1 << 0);
    pub(super) const WRITE: Caps = Caps(1 << 1);
    pub(super) const SUBS_READ: Caps = Caps(1 << 5);
    pub(super) const SUBS_WRITE: Caps = Caps(1 << 6);
    pub(super) const NO_EXPORT: Caps = Caps(1 << 7);
    const INACTIVE: Caps = Caps(1 << 8);
    pub(super) const UMP_ENDPOINT: Caps = Caps(1 << 9);

    /// Returns whether another app may subscribe to the port in
    /// `direction`, reading from an input or writing to an output.
    pub(super) fn allows(self, direction: Direction) -> bool {
        self.has(match direction {
            Direction::Input => Caps::READ | Caps::SUBS_READ,
            Direction::Output => Caps::WRITE | Caps::SUBS_WRITE,
        })
    }

    /// Returns whether the port stays out of other apps' lists or is
    /// inactive.
    pub(super) fn is_hidden(self) -> bool {
        self.0 & (Caps::NO_EXPORT | Caps::INACTIVE).0 != 0
    }

    /// Returns whether the port stands for a MIDI 2.0 device's whole
    /// endpoint.
    pub(super) fn is_endpoint(self) -> bool {
        self.has(Caps::UMP_ENDPOINT)
    }

    fn has(self, caps: Caps) -> bool {
        self.0 & caps.0 == caps.0
    }
}

impl BitOr for Caps {
    type Output = Caps;

    fn bitor(self, other: Caps) -> Caps {
        Caps(self.0 | other.0)
    }
}

/// The MIDI that a client reads and writes: MIDI 1.0's events, or UMP at
/// either protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Version {
    Legacy,
    UmpMidi1,
    UmpMidi2,
}

impl Version {
    fn from_raw(raw: c_int) -> Version {
        match raw {
            1 => Version::UmpMidi1,
            2 => Version::UmpMidi2,
            _ => Version::Legacy,
        }
    }

    fn raw(self) -> c_int {
        match self {
            Version::Legacy => 0,
            Version::UmpMidi1 => 1,
            Version::UmpMidi2 => 2,
        }
    }
}

/// Which way a client's MIDI goes. `Input` only reads, and an output's
/// `Duplex` writes too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Streams {
    Input,
    Duplex,
}

/// Returns whether this alsa-lib has the UMP calls, so the app's clients
/// can speak MIDI 2.0.
pub(super) fn has_ump() -> bool {
    ump().is_some()
}

/// Returns the error that a negative alsa-lib error number means.
fn refused(code: c_int) -> OpenError {
    match code.saturating_neg() {
        libc::ENOMEM => OpenError::NoMemory,
        libc::EBUSY => OpenError::InUse,
        libc::ENOENT | libc::ENXIO | libc::ENODEV => OpenError::Gone,
        other => OpenError::System(u32::try_from(other).unwrap_or(0)),
    }
}

/// Returns `code`, unless it's an error number.
fn check(code: c_int) -> Result<c_int, OpenError> {
    if code < 0 {
        Err(refused(code))
    } else {
        Ok(code)
    }
}

/// Returns `text` as a C string, without any NUL in it.
fn c_string(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

/// Returns the name of the app's clients, which is the app's name.
pub(super) fn client_name() -> &'static CStr {
    static NAME: OnceLock<CString> = OnceLock::new();
    NAME.get_or_init(|| c_string(crate::app_name::app_name()))
}

/// The kernel's `struct snd_seq_client_pool`, which holds a client's rooms in
/// events.
#[repr(C)]
#[derive(Default)]
struct ClientPool {
    client: c_int,
    output_pool: c_int,
    input_pool: c_int,
    output_room: c_int,
    output_free: c_int,
    input_free: c_int,
    reserved: [[u8; 32]; 2],
}

/// The room for what an app hasn't read yet, in events.
#[derive(Debug, Clone, Copy)]
pub(super) struct AppRoom {
    /// How many the kernel holds at most.
    pub(super) events: usize,
    /// How many more it has room for now.
    pub(super) free: usize,
}

/// A sequencer client of the app's own, which closes when it drops.
#[derive(Debug)]
pub(super) struct Client {
    handle: *mut sys::snd_seq_t,
    /// The UMP calls for a client that speaks UMP, or `None` for a MIDI 1.0
    /// one.
    ump: Option<&'static Ump>,
    /// The device that the client is for, if any, with the client's own port
    /// for it, as set by [`for_device`](Self::for_device).
    device: Option<(u8, Address)>,
}

// SAFETY: alsa-lib's handle may move between threads, and one thread at a
// time uses a client, the one that holds it or its lock.
unsafe impl Send for Client {}

impl Client {
    /// Opens a non-blocking client named after the app, for `streams`, at
    /// MIDI `version`. A client at a UMP version reads each packet as it was
    /// sent, at either protocol.
    ///
    /// A UMP version returns [`OpenError::NoBackend`] if this alsa-lib has
    /// no UMP calls.
    pub(super) fn open(streams: Streams, version: Version) -> Result<Client, OpenError> {
        let streams = match streams {
            Streams::Input => OPEN_INPUT,
            Streams::Duplex => OPEN_INPUT | OPEN_OUTPUT,
        };
        let mut handle = ptr::null_mut();
        // SAFETY: the call writes the handle, and "default" names the
        // sequencer in alsa-lib's configuration.
        check(unsafe {
            sys::snd_seq_open(&raw mut handle, c"default".as_ptr(), streams, NONBLOCK)
        })?;
        if handle.is_null() {
            return Err(OpenError::NoMemory);
        }
        let mut client = Client {
            handle,
            ump: None,
            device: None,
        };
        // SAFETY: the open handle and a name that lives as long as the app.
        unsafe { sys::snd_seq_set_client_name(client.handle, client_name().as_ptr()) };
        if version != Version::Legacy {
            let ump = ump().ok_or(OpenError::NoBackend)?;
            // SAFETY: the open handle, and alsa-lib's own function, found by
            // its name.
            check(unsafe { (ump.set_midi_version)(client.handle, version.raw()) })?;
            // The kernel's own upgrade leaves a note-on at velocity 0 a
            // note-on, which in MIDI 2.0 starts a note.
            // SAFETY: as above.
            check(unsafe { (ump.set_conversion)(client.handle, 0) })?;
            client.ump = Some(ump);
        }
        Ok(client)
    }

    /// Raises the client's room for unread events from the kernel's 200 to
    /// [`ROOM`], so a SysEx dump that comes at once waits while the
    /// client's thread wakes, rather than being dropped.
    ///
    /// It first sizes alsa-lib's read buffer for as many events, so a SysEx
    /// that another app sends as one event, which the room may hold whole,
    /// is never too long to read.
    pub(super) fn with_input_room(self) -> Client {
        let bytes = ROOM.saturating_mul(size_of::<sys::snd_seq_ump_event_t>());
        // SAFETY: the open handle, and if alsa-lib can't make the buffer, it
        // keeps its old one.
        if unsafe { sys::snd_seq_set_input_buffer_size(self.handle, bytes) } >= 0 {
            // SAFETY: the open handle, and a size that the kernel refuses
            // changes nothing.
            unsafe { sys::snd_seq_set_client_pool_input(self.handle, ROOM) };
        }
        self
    }

    /// Makes the client, whose own `port` serves `device`, read only what the
    /// device sends and what the System client announces, ignoring what
    /// another app sends straight to its port.
    ///
    /// After an overrun, which may have dropped the announcement that the
    /// device left, the client checks that the two are still connected, and
    /// reads that the device left if not. A device that left and came back
    /// may have the same address, but no connection.
    pub(super) fn for_device(mut self, port: u8, device: Address) -> Client {
        self.device = Some((port, device));
        self
    }

    /// Creates a port named `name` with `caps` on the client, and returns
    /// its number.
    pub(super) fn port(&self, name: &str, caps: Caps) -> Result<u8, OpenError> {
        let name = c_string(name);
        // SAFETY: the open handle and a name that lives through the call.
        let port = check(unsafe {
            sys::snd_seq_create_simple_port(
                self.handle,
                name.as_ptr(),
                caps.0,
                TYPE_MIDI_GENERIC | TYPE_APPLICATION,
            )
        })?;
        u8::try_from(port).map_err(|_| OpenError::NoRoom)
    }

    /// Deletes the client's `port`, which ends its subscriptions.
    ///
    /// A test uses it to unplug a device whose address stays free.
    #[cfg(test)]
    pub(super) fn delete_port(&self, port: u8) -> Result<(), OpenError> {
        // SAFETY: the open handle, and the call only deletes a port of its
        // own.
        check(unsafe { sys::snd_seq_delete_simple_port(self.handle, c_int::from(port)) }).map(drop)
    }

    /// Subscribes the client's `port` to what `from` sends.
    pub(super) fn connect_from(&self, port: u8, from: Address) -> Result<(), OpenError> {
        // SAFETY: the open handle, and the call only subscribes.
        check(unsafe {
            sys::snd_seq_connect_from(
                self.handle,
                c_int::from(port),
                c_int::from(from.client),
                c_int::from(from.port),
            )
        })
        .map(drop)
    }

    /// Subscribes `to` to what the client's `port` sends.
    pub(super) fn connect_to(&self, port: u8, to: Address) -> Result<(), OpenError> {
        // SAFETY: the open handle, and the call only subscribes.
        check(unsafe {
            sys::snd_seq_connect_to(
                self.handle,
                c_int::from(port),
                c_int::from(to.client),
                c_int::from(to.port),
            )
        })
        .map(drop)
    }

    /// Ends `to`'s subscription to what the client's `port` sends, and waits
    /// up to ten seconds until a card has taken what it was sent.
    ///
    /// The client's close would wait as long, and until it ends, the kernel
    /// opens and closes no other client on the computer.
    pub(super) fn disconnect(&self, port: u8, to: Address) {
        // SAFETY: the open handle, and the call only ends a subscription.
        unsafe {
            sys::snd_seq_disconnect_to(
                self.handle,
                c_int::from(port),
                c_int::from(to.client),
                c_int::from(to.port),
            )
        };
    }

    /// Returns whether the client's `port` is subscribed to `device`, or
    /// `device` to it.
    fn is_connected(&self, port: u8, device: Address) -> bool {
        // SAFETY: the open handle.
        let client = unsafe { sys::snd_seq_client_id(self.handle) };
        let mut subscription = ptr::null_mut();
        // SAFETY: the call writes the pointer.
        let made = unsafe { sys::snd_seq_port_subscribe_malloc(&raw mut subscription) };
        // Without memory for the query, the two count as connected.
        let (Ok(client), true) = (u8::try_from(client), made >= 0) else {
            return true;
        };
        let (own, device) = (Address { client, port }.into(), device.into());
        let is_connected = [(own, device), (device, own)].iter().any(|(from, to)| {
            // SAFETY: the open handle, the allocated subscription, and two
            // addresses that live through the calls.
            unsafe {
                sys::snd_seq_port_subscribe_set_sender(subscription, from);
                sys::snd_seq_port_subscribe_set_dest(subscription, to);
                sys::snd_seq_get_port_subscription(self.handle, subscription) >= 0
            }
        });
        // SAFETY: the subscription made, freed once.
        unsafe { sys::snd_seq_port_subscribe_free(subscription) };
        is_connected
    }

    /// Returns the room of the app whose client is `client`, or `None` for a
    /// client of the kernel's, such as a card's.
    pub(super) fn room_at(&self, client: u8) -> Option<AppRoom> {
        // `SNDRV_SEQ_IOCTL_GET_CLIENT_POOL`. alsa-lib's own call for it asks
        // for the caller's client alone.
        const GET_CLIENT_POOL: libc::Ioctl = libc::_IOWR::<ClientPool>(b'S' as u32, 0x4B);
        let mut pool = ClientPool {
            client: client.into(),
            ..ClientPool::default()
        };
        let fd = self.poll_fds().first()?.fd;
        // SAFETY: the sequencer's open descriptor, and the struct that this
        // request reads and fills.
        let answer = unsafe { libc::ioctl(fd, GET_CLIENT_POOL, &raw mut pool) };
        let events = usize::try_from(pool.input_pool).ok()?;
        (answer >= 0 && events > 0).then(|| AppRoom {
            events,
            free: usize::try_from(pool.input_free).unwrap_or(0),
        })
    }

    /// Returns the descriptors that a poll waits on for an event to come in.
    pub(super) fn poll_fds(&self) -> Vec<libc::pollfd> {
        // SAFETY: the handle is open.
        let count = unsafe { sys::snd_seq_poll_descriptors_count(self.handle, libc::POLLIN) };
        let count = c_uint::try_from(count).unwrap_or(0);
        let empty = libc::pollfd {
            fd: -1,
            events: 0,
            revents: 0,
        };
        let mut fds = vec![empty; count as usize];
        // SAFETY: `fds` has room for `count` descriptors, which the call
        // fills.
        let filled = unsafe {
            sys::snd_seq_poll_descriptors(self.handle, fds.as_mut_ptr().cast(), count, libc::POLLIN)
        };
        fds.truncate(usize::try_from(filled).unwrap_or(0));
        fds
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: the open handle, closed once, which also ends its ports
        // and subscriptions.
        unsafe { sys::snd_seq_close(self.handle) };
    }
}
