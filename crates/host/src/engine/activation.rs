//! A VST3 host's setup and activation, which come apart, and which some hosts
//! make on another thread than the instance's.
//!
//! The SDK puts both on the main thread, but `MuseScore` Studio makes them on
//! its audio engine's. A setup is only stored, so any thread stores it. An
//! activation runs the plugin's own code, which belongs to the instance's
//! thread, so the next tick activates there.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use super::request::{Finish, Request};
use super::{BuiltFrom, Engine, HostLink, Main, Setup};
use crate::Plugin;

/// How long an activation on another thread waits for a tick, which is about
/// six of them. The host's blocks are silent until one comes.
///
/// Longer under Miri, which can take more than that for one tick.
const ACTIVATION_WAIT: Duration = Duration::from_millis(if cfg!(miri) { 5_000 } else { 100 });

/// What a VST3 host said about the next activation.
#[derive(Debug)]
pub(super) struct Activation {
    /// The setup that it builds for.
    setup: Mutex<Option<Setup>>,
    /// Whether to activate, as 1, or to deactivate, as 0: the last call on
    /// another thread than the instance's.
    asked: Request,
}

impl Activation {
    pub(super) fn new() -> Self {
        Activation {
            setup: Mutex::new(None),
            asked: Request::new(),
        }
    }
}

impl<P: Plugin, H: HostLink> Engine<P, H> {
    /// Sets the setup that the next activation builds for. While active, the
    /// running processor keeps its own until then, because some hosts set a
    /// plugin up again and activate it with no deactivation between. Refused,
    /// the setup would be lost, and that activation would build for the old
    /// sample rate. Thread: any.
    pub(crate) fn set_setup(&self, setup: Setup) {
        let next = self.activation.setup.lock();
        *next.unwrap_or_else(PoisonError::into_inner) = Some(setup);
    }

    /// Activates the instance for the host's setup, or deactivates it, and
    /// returns whether it did.
    ///
    /// On another thread than the instance's, the next tick does it, and the
    /// call returns true. An activation [waits](Self::await_tick) there for
    /// that tick, so that the host's first block plays. Thread: any.
    pub(crate) fn set_active(&self, active: bool) -> bool {
        let asked = &self.activation.asked;
        let Some(main) = self.main.owned() else {
            // A host built on JUCE resets a plugin with both calls in a row,
            // on its audio thread at times. When no tick has done the first,
            // the processor plays on, and its next block resets it.
            if active && self.is_current() && asked.withdraw(0) {
                self.request_reset();
                return true;
            }
            asked.ask(active.into());
            if active {
                self.await_tick(asked, ACTIVATION_WAIT);
            }
            return true;
        };
        // This call is newer.
        asked.forget();
        let done = self.switch(main, active);
        if active && done {
            // The host may have read the latency before activating, as JUCE's
            // hosting does.
            self.tell_latency(main);
        }
        done
    }

    /// Whether a call on another thread still waits for its tick. Thread: any.
    pub(crate) fn awaits_activation(&self) -> bool {
        self.activation.asked.waits()
    }

    /// Does what the host asked for last on another thread, if anything. While
    /// the plugin is busy in a call that reached the host, a later tick does.
    pub(super) fn activate_asked(&self, main: &Main<P, H>) {
        if main.plugin.try_borrow_mut().is_err() {
            return;
        }
        let _finish = Finish(&self.activation.asked);
        if let Some(active) = self.activation.asked.take() {
            self.guard(false, || self.switch(main, active != 0));
        }
    }

    fn switch(&self, main: &Main<P, H>, active: bool) -> bool {
        if !active {
            return self.deactivate(main);
        }
        self.activate(main, self.next_setup(), self.layout())
    }

    fn next_setup(&self) -> Setup {
        let next = self.activation.setup.lock();
        next.unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(Setup::FALLBACK)
    }

    /// Whether a processor runs that an activation would only build again.
    /// Thread: any.
    fn is_current(&self) -> bool {
        let slot = self.audio.try_hold();
        let running = slot.as_ref().and_then(|slot| slot.as_ref());
        running.is_some_and(|audio| {
            audio.serves(BuiltFrom {
                setup: self.next_setup(),
                latency: self.latency(),
                loads: self.loads(),
            })
        })
    }

    /// How many loads the session has stored, from the host or a preset.
    pub(super) fn loads(&self) -> u64 {
        self.set.clock().writer().stored_count()
    }
}
