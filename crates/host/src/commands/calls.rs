//! The calls that wait for the plugin's tick, [`CallQueue`], which an
//! editor's parts share with the engine, and [`run_calls`], which the
//! engine's tick runs them with.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
#[cfg(hapto_editor)]
use std::panic::{self, AssertUnwindSafe};

use serde_json::Value as Json;

#[cfg(hapto_editor)]
use crate::Plugin;
#[cfg(hapto_editor)]
use crate::engine::Clear;
#[cfg(hapto_editor)]
use crate::faults::{Fault, Faults};

/// What takes a call's result: the value, or the reason it failed.
pub(crate) type Answer = Box<dyn FnOnce(Result<Json, String>)>;

/// One call waiting for the plugin's tick.
#[cfg_attr(
    not(hapto_editor),
    expect(
        dead_code,
        reason = "only an exporter that shows an editor runs the calls"
    )
)]
struct Waiting {
    command: String,
    args: Json,
    answer: Answer,
}

/// The calls that an instance's editors made, in order, until the plugin's
/// next tick runs them.
#[derive(Default)]
pub(crate) struct CallQueue {
    waiting: RefCell<VecDeque<Waiting>>,
    /// Whether the engine is running a command now.
    running: Cell<bool>,
}

impl CallQueue {
    /// Queues a call of `command` with `args`, whose result goes to
    /// `answer`.
    pub(crate) fn push(&self, command: &str, args: Json, answer: Answer) {
        self.waiting.borrow_mut().push_back(Waiting {
            command: command.to_owned(),
            args,
            answer,
        });
    }

    /// Whether the engine is running a command now.
    pub(crate) fn running(&self) -> bool {
        self.running.get()
    }
}

impl std::fmt::Debug for CallQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let waiting: Vec<String> = self
            .waiting
            .try_borrow()
            .map(|waiting| waiting.iter().map(|call| call.command.clone()).collect())
            .unwrap_or_default();
        f.debug_struct("CallQueue")
            .field("waiting", &waiting)
            .field("running", &self.running.get())
            .finish()
    }
}

/// Runs the calls that wait in `queue` with `plugin`, in order, and answers
/// each. A call made while they run waits for the next tick. A panic in a
/// command fails its call and counts as a [`Fault::CommandPanic`] in
/// `faults`, and the calls after it still run.
#[cfg(hapto_editor)]
pub(crate) fn run_calls<P: Plugin>(queue: &CallQueue, plugin: &mut P, faults: &Faults) {
    queue.running.set(true);
    let _running = Clear(&queue.running);
    for Waiting {
        command,
        args,
        answer,
    } in queue.waiting.take()
    {
        match panic::catch_unwind(AssertUnwindSafe(|| {
            P::COMMANDS.call(plugin, &command, args)
        })) {
            Ok(result) => answer(result),
            Err(_) => {
                faults.record(Fault::CommandPanic);
                answer(Err(format!("the command {command:?} panicked")));
            }
        }
    }
}
