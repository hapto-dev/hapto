//! One instance behind the C interface: the plugin's [`Engine`], linked to
//! the host's callbacks, with the interface's block and status codes.

use hapto_params::{HostEvent, ParamId, ParamSet};

#[cfg(target_os = "macos")]
use super::abi::HOST_WAITS_FOR_MAIN;
use super::abi::{
    HOST_NO_MIDI_REPORT, HaptoHost, HaptoProcess, RESTART_LATENCY, RESTART_STATE, RESTART_VALUES,
    STATUS_CONTINUE, STATUS_CONTINUE_IF_NOT_QUIET, STATUS_SLEEP, STATUS_TAIL,
};
use crate::Status;
use crate::engine::{Engine, HostLink, Restart};

/// An instance as `create` makes it: the engine, linked to the host's
/// callbacks.
pub(super) type Instance<P> = Engine<P, Callbacks>;

/// The host's callbacks, as the engine reaches them.
#[derive(Debug, Clone, Copy)]
pub(super) struct Callbacks(pub(super) HaptoHost);

// SAFETY: the pointers cross threads unread. The engine calls the callbacks,
// with their context, only inside `idle` or `destroy`, on the thread that
// made that call (`tell` and `restart` below). The header lets it do so.
unsafe impl Send for Callbacks {}

impl HostLink for Callbacks {
    /// The host reads the latency as `activate` returns.
    const ACTIVATION_TELLS_LATENCY: bool = true;
    /// The host writes its automation through `set`, on any thread.
    const QUEUES: bool = false;
    /// The C interface has no call that reads them.
    const READS_ARTICULATIONS: bool = false;
    /// The C interface has no call that lists anything from them.
    const READS_PROFILES: bool = false;
    /// The C interface's caller says with `HAPTO_MIDI_CI`, for each block,
    /// whether it passes the plugin SysEx and sends on the SysEx that the
    /// plugin sends back, without handling MIDI-CI for the plugin itself.
    const ANSWERS_MIDI_CI: bool = true;

    /// The caller turns them off with `HAPTO_HOST_NO_MIDI_REPORT`.
    fn reports_midi(&self) -> bool {
        self.0.flags & HOST_NO_MIDI_REPORT == 0
    }

    /// The caller asks for it with `HAPTO_HOST_WAITS_FOR_MAIN`. Only the
    /// process's main thread runs a body that another thread hands it, so an
    /// instance that any other thread creates refuses the call instead.
    #[cfg(target_os = "macos")]
    fn waits_for_main(&self) -> bool {
        self.0.flags & HOST_WAITS_FOR_MAIN != 0 && crate::main_thread::is_current()
    }

    fn tell(&self, _set: &ParamSet, event: HostEvent) {
        let host = self.0;
        let index = |id: ParamId| id.index() as u32;
        // SAFETY: the header's contract for `HaptoHost`: the callbacks and
        // their `context` stay valid until `destroy` returns. They may be
        // called inside `idle` or `destroy`, on the thread that made that
        // call, the only places the engine calls this. None unwinds.
        unsafe {
            match event {
                HostEvent::Begin(id) => {
                    if let Some(begin) = host.begin_edit {
                        begin(host.context, index(id));
                    }
                }
                HostEvent::Value { id, normalized } => {
                    if let Some(perform) = host.perform_edit {
                        perform(host.context, index(id), normalized);
                    }
                }
                HostEvent::End(id) => {
                    if let Some(end) = host.end_edit {
                        end(host.context, index(id));
                    }
                }
            }
        }
    }

    /// The caller leaves the callback null if it can't show a value from
    /// `idle`.
    fn shows_at_tick(&self) -> bool {
        self.0.show_value.is_some()
    }

    fn show_value(&self, _set: &ParamSet, id: ParamId, normalized: f64) {
        if let Some(show) = self.0.show_value {
            // SAFETY: as in `tell`.
            unsafe { show(self.0.context, id.index() as u32, normalized) };
        }
    }

    fn restart(&self, restart: Restart) {
        let mut flags = 0;
        if restart.values {
            flags |= RESTART_VALUES;
        }
        if restart.latency {
            flags |= RESTART_LATENCY;
        }
        if let Some(callback) = self.0.restart {
            // SAFETY: as in `tell`: a callback the header keeps valid until
            // `destroy` returns, called inside `idle`, on its thread.
            unsafe { callback(self.0.context, flags) };
        }
    }

    /// The restart callback again, with `HAPTO_RESTART_STATE` alone.
    fn state_changed(&self) {
        if let Some(callback) = self.0.restart {
            // SAFETY: as in `restart`. A host may `destroy` the instance
            // inside the first call; the engine reads its link to the host
            // again before this one, and a destroy inside a tick clears it,
            // so this runs only while the callbacks are still valid.
            unsafe { callback(self.0.context, RESTART_STATE) };
        }
    }
}

/// The status as the C interface answers it.
pub(super) fn status_code(status: Status) -> u32 {
    match status {
        Status::Continue => STATUS_CONTINUE,
        Status::ContinueIfNotQuiet => STATUS_CONTINUE_IF_NOT_QUIET,
        Status::Tail => STATUS_TAIL,
        Status::Sleep => STATUS_SLEEP,
    }
}

/// Returns the slice of `count` items at `items` that a host lends.
///
/// # Safety
///
/// `items` is null, or points to `count` items that stay valid for reads
/// and unchanged for `'a`.
pub(super) unsafe fn lent<'a, T>(items: *const T, count: u32) -> &'a [T] {
    if items.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: the caller's contract, with `items` non-null and `count`
    // above 0 here.
    unsafe { std::slice::from_raw_parts(items, count as usize) }
}

/// Returns the slice of `count` items at `items` that a host lends to write.
///
/// # Safety
///
/// `items` is null, or points to `count` items that stay valid for writes,
/// and that nothing else touches, for `'a`.
pub(super) unsafe fn lent_mut<'a, T>(items: *mut T, count: u32) -> &'a mut [T] {
    if items.is_null() || count == 0 {
        return &mut [];
    }
    // SAFETY: the caller's contract, with `items` non-null and `count`
    // above 0 here.
    unsafe { std::slice::from_raw_parts_mut(items, count as usize) }
}

/// Zeroes every output channel.
///
/// # Safety
///
/// `block.outputs` is null or holds `output_count` channel pointers, each
/// null or valid for writing `frames` floats until the caller returns, with
/// nothing else reading or writing them meanwhile.
pub(super) unsafe fn silence(block: &HaptoProcess) {
    let frames = block.frames as usize;
    // SAFETY: the caller's contract gives `output_count` pointers for the
    // call, as `lent` requires.
    for &channel in unsafe { lent(block.outputs, block.output_count) } {
        if !channel.is_null() {
            // SAFETY: the caller's contract: a non-null output channel is
            // valid for writing `frames` floats.
            unsafe { std::ptr::write_bytes(channel, 0, frames) };
        }
    }
}
