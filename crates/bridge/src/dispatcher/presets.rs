//! How a [`Dispatcher`](super::Dispatcher) reaches the plugin's presets.

use crate::{PresetReason, PresetRef, PresetsState};

/// How a [`Dispatcher`](crate::Dispatcher) reaches the plugin's presets,
/// which `hapto-webview` gives it from the editor's parts
/// ([`Dispatcher::with_presets`](crate::Dispatcher::with_presets)).
///
/// Each request that fails returns a [`PresetFailure`]: why, which the
/// page's promise rejects with as its error's `reason`, and the text of what
/// went wrong, as its message.
///
/// Thread: UI, as the dispatcher's.
///
/// # Examples
///
/// Presets that only keep the name of the one loaded last, as a test's
/// might:
///
/// ```
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// use hapto_bridge::{
///     BoundValues, Dispatcher, PresetAccess, PresetEntry, PresetFailure, PresetKind, PresetRef,
///     PresetsState,
/// };
/// use hapto_params::{Kind, ParamDecl, ParamSet};
///
/// #[derive(Clone, Default)]
/// struct Loaded(Rc<RefCell<Option<PresetRef>>>);
///
/// impl PresetAccess for Loaded {
///     fn changes(&mut self) -> u64 {
///         u64::from(self.0.borrow().is_some())
///     }
///
///     fn state(&mut self) -> Option<PresetsState> {
///         let init = PresetEntry { kind: PresetKind::Factory, name: "Init".into(), category: None };
///         let current = self.0.borrow().clone();
///         Some(PresetsState { presets: vec![init], current, modified: false })
///     }
///
///     fn load(&mut self, preset: &PresetRef) -> Result<(), PresetFailure> {
///         *self.0.borrow_mut() = Some(preset.clone());
///         Ok(())
///     }
/// }
///
/// let set = ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)])?;
/// let ui = set.take_ui().expect("the first UI handle");
/// let loaded = Loaded::default();
/// let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::<String>::new())
///     .with_presets(loaded.clone());
/// native.receive(r#"{"type":"ready","protocol":9}"#);
/// native.receive(
///     r#"{"type":"loadPreset","call":1,"preset":{"kind":"factory","name":"Init"}}"#,
/// );
/// native.tick();
/// let posted = native.outbox_mut();
/// assert!(posted[1].starts_with(r#"{"type":"presets""#), "the new state");
/// assert_eq!(posted[2], r#"{"type":"reply","call":1,"result":{"status":"ok","value":null}}"#);
/// # Ok::<(), hapto_params::DeclError>(())
/// ```
pub trait PresetAccess {
    /// Returns a count that goes up whenever the list, the current preset or
    /// whether it is modified may have changed, so a tick reads the state
    /// again only then.
    fn changes(&mut self) -> u64;

    /// Returns the presets' state now, or `None` for a plugin without
    /// presets.
    fn state(&mut self) -> Option<PresetsState>;

    /// Reads the user's presets again, as a page's start does, so one that
    /// another instance saved shows. By default it does nothing.
    fn refresh(&mut self) {}

    /// Loads `preset`.
    ///
    /// # Errors
    ///
    /// What went wrong, such as a preset that isn't there.
    fn load(&mut self, preset: &PresetRef) -> Result<(), PresetFailure>;

    /// Saves the state as the user's preset `name`, replacing one of that
    /// name. By default it refuses, as for a plugin without user presets.
    ///
    /// # Errors
    ///
    /// What went wrong, such as a name that can't be a file's.
    fn save(&mut self, name: &str) -> Result<(), PresetFailure> {
        let _ = name;
        Err(PresetFailure::no_presets())
    }

    /// Renames the user's preset `name` to `to`. By default it refuses.
    ///
    /// # Errors
    ///
    /// What went wrong, such as a name that another preset has.
    fn rename(&mut self, name: &str, to: &str) -> Result<(), PresetFailure> {
        let _ = (name, to);
        Err(PresetFailure::no_presets())
    }

    /// Deletes the user's preset `name`. By default it refuses.
    ///
    /// # Errors
    ///
    /// What went wrong, such as a preset that isn't there.
    fn delete(&mut self, name: &str) -> Result<(), PresetFailure> {
        let _ = name;
        Err(PresetFailure::no_presets())
    }
}

/// Why a request about a preset failed, and the text of what went wrong.
///
/// # Examples
///
/// ```
/// use hapto_bridge::{PresetFailure, PresetReason};
///
/// let failure = PresetFailure::no_presets();
/// assert_eq!(failure.reason, PresetReason::NoPresets);
/// assert_eq!(failure.message, "the plugin has no presets");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetFailure {
    /// Why, for the page to tell its user.
    pub reason: PresetReason,
    /// What went wrong, for a developer.
    pub message: String,
}

impl PresetFailure {
    /// Returns what a request gets from a plugin without presets.
    pub fn no_presets() -> PresetFailure {
        PresetFailure {
            reason: PresetReason::NoPresets,
            message: "the plugin has no presets".to_owned(),
        }
    }
}

/// The [`PresetAccess`] of a dispatcher that was given none: a plugin without
/// presets.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct NoPresets;

impl PresetAccess for NoPresets {
    fn changes(&mut self) -> u64 {
        0
    }

    fn state(&mut self) -> Option<PresetsState> {
        None
    }

    fn load(&mut self, _preset: &PresetRef) -> Result<(), PresetFailure> {
        Err(PresetFailure::no_presets())
    }
}
