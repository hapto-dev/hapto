//! The plugin's presets through the dispatcher: the snapshot carries their
//! state, a change by any origin is posted once at the next tick, each
//! request reaches the plugin's side and is answered at the next tick after
//! the new state, a refused one with its reason and its message, and each
//! `ready` reads the user's presets again.

use std::cell::RefCell;
use std::rc::Rc;

use hapto_bridge::{
    BoundValues, CallResult, Dispatcher, NativeMessage, PresetAccess, PresetEntry, PresetFailure,
    PresetKind, PresetReason, PresetRef, PresetsState,
};
use hapto_params::{Kind, ParamDecl, ParamSet};

/// Presets kept in memory, as the plugin's side would keep them.
#[derive(Default)]
struct Kept {
    user: Vec<String>,
    current: Option<PresetRef>,
    changes: u64,
    refreshes: u32,
    /// What each request asked for, in order.
    asked: Vec<String>,
}

#[derive(Clone, Default)]
struct Shelf(Rc<RefCell<Kept>>);

impl Shelf {
    fn changed(&self) {
        self.0.borrow_mut().changes += 1;
    }
}

impl PresetAccess for Shelf {
    fn changes(&mut self) -> u64 {
        self.0.borrow().changes
    }

    fn state(&mut self) -> Option<PresetsState> {
        let kept = self.0.borrow();
        let init = PresetEntry {
            kind: PresetKind::Factory,
            name: "Init".into(),
            category: None,
        };
        let user = kept.user.iter().map(|name| PresetEntry {
            kind: PresetKind::User,
            name: name.clone(),
            category: None,
        });
        Some(PresetsState {
            presets: std::iter::once(init).chain(user).collect(),
            current: kept.current.clone(),
            modified: false,
        })
    }

    fn refresh(&mut self) {
        self.0.borrow_mut().refreshes += 1;
    }

    fn load(&mut self, preset: &PresetRef) -> Result<(), PresetFailure> {
        let mut kept = self.0.borrow_mut();
        kept.asked.push(format!("load {}", preset.name));
        if preset.name == "Missing" {
            return Err(PresetFailure {
                reason: PresetReason::NotFound,
                message: "no preset is named \"Missing\"".into(),
            });
        }
        kept.current = Some(preset.clone());
        kept.changes += 1;
        Ok(())
    }

    fn save(&mut self, name: &str) -> Result<(), PresetFailure> {
        let mut kept = self.0.borrow_mut();
        kept.asked.push(format!("save {name}"));
        kept.user.push(name.to_owned());
        kept.changes += 1;
        Ok(())
    }

    fn rename(&mut self, name: &str, to: &str) -> Result<(), PresetFailure> {
        self.0
            .borrow_mut()
            .asked
            .push(format!("rename {name} {to}"));
        Ok(())
    }

    fn delete(&mut self, name: &str) -> Result<(), PresetFailure> {
        self.0.borrow_mut().asked.push(format!("delete {name}"));
        Ok(())
    }
}

/// The native side of a page over one parameter and `presets`, after a
/// `ready`, and what it posted for it.
fn page(presets: Option<Shelf>) -> (Dispatcher<Vec<String>>, Vec<NativeMessage>) {
    let set =
        ParamSet::from_decls([ParamDecl::new("gain", "Gain", Kind::Bool, 0.0)]).expect("declared");
    let ui = set.take_ui().expect("the first UI handle");
    let mut native = Dispatcher::new(ui, BoundValues::new(), Vec::new());
    if let Some(presets) = presets {
        native = native.with_presets(presets);
    }
    native.receive(r#"{"type":"ready","protocol":9}"#);
    let posted = got(&mut native);
    (native, posted)
}

/// Takes what the native side posted since the last call.
fn got(native: &mut Dispatcher<Vec<String>>) -> Vec<NativeMessage> {
    std::mem::take(native.outbox_mut())
        .iter()
        .map(|text| serde_json::from_str(text).expect("a native message"))
        .collect()
}

#[test]
fn the_snapshot_carries_the_presets_and_a_plugin_without_them_sends_none() {
    let shelf = Shelf::default();
    let (_, posted) = page(Some(shelf.clone()));
    let [NativeMessage::Snapshot { presets, .. }] = &posted[..] else {
        panic!("a snapshot: {posted:?}");
    };
    let presets = presets.as_ref().expect("the plugin has presets");
    assert_eq!(presets.presets[0].name, "Init");
    assert_eq!(
        shelf.0.borrow().refreshes,
        1,
        "the ready read the user's again"
    );

    let (_, posted) = page(None);
    let [NativeMessage::Snapshot { presets: None, .. }] = &posted[..] else {
        panic!("a snapshot without presets: {posted:?}");
    };
}

#[test]
fn a_request_reaches_the_plugin_and_is_answered_after_the_new_state() {
    let shelf = Shelf::default();
    let (mut native, _) = page(Some(shelf.clone()));
    native.receive(r#"{"type":"loadPreset","call":3,"preset":{"kind":"factory","name":"Init"}}"#);
    assert!(got(&mut native).is_empty(), "answered at the tick");
    native.tick();
    let posted = got(&mut native);
    let [
        NativeMessage::Presets { state },
        NativeMessage::Reply { call: 3, result },
    ] = &posted[..]
    else {
        panic!("the state, then the reply: {posted:?}");
    };
    assert_eq!(
        state.current.as_ref().map(|preset| preset.name.as_str()),
        Some("Init")
    );
    assert_eq!(
        *result,
        CallResult::Ok {
            value: serde_json::value::RawValue::NULL.to_owned()
        }
    );

    for request in [
        r#"{"type":"savePreset","call":4,"name":"Mine"}"#,
        r#"{"type":"renamePreset","call":5,"name":"Mine","to":"Lead"}"#,
        r#"{"type":"deletePreset","call":6,"name":"Lead"}"#,
    ] {
        native.receive(request);
    }
    native.tick();
    let replies: Vec<u32> = got(&mut native)
        .iter()
        .filter_map(|message| match message {
            NativeMessage::Reply { call, .. } => Some(*call),
            _ => None,
        })
        .collect();
    assert_eq!(replies, [4, 5, 6]);
    assert_eq!(
        shelf.0.borrow().asked,
        ["load Init", "save Mine", "rename Mine Lead", "delete Lead"]
    );
}

#[test]
fn a_refused_request_is_answered_with_its_reason() {
    let (mut native, _) = page(Some(Shelf::default()));
    native.receive(r#"{"type":"loadPreset","call":1,"preset":{"kind":"user","name":"Missing"}}"#);
    native.tick();
    let posted = got(&mut native);
    let [NativeMessage::Reply { call: 1, result }] = &posted[..] else {
        panic!("only the reply, because nothing changed: {posted:?}");
    };
    let message = "no preset is named \"Missing\"".to_owned();
    let reason = Some(PresetReason::NotFound);
    assert_eq!(*result, CallResult::Err { message, reason });
    assert!(
        NativeMessage::Reply {
            call: 1,
            result: result.clone()
        }
        .encode()
        .ends_with(r#""reason":"notFound"}}"#)
    );

    let (mut native, _) = page(None);
    native.receive(r#"{"type":"savePreset","call":2,"name":"Mine"}"#);
    native.tick();
    let posted = got(&mut native);
    let [
        NativeMessage::Reply {
            call: 2,
            result: CallResult::Err { message, reason },
        },
    ] = &posted[..]
    else {
        panic!("a refusal: {posted:?}");
    };
    assert_eq!(message, "the plugin has no presets");
    assert_eq!(*reason, Some(PresetReason::NoPresets));
}

#[test]
fn a_change_by_another_origin_is_posted_once_at_the_next_tick() {
    let shelf = Shelf::default();
    let (mut native, _) = page(Some(shelf.clone()));
    native.tick();
    assert!(got(&mut native).is_empty(), "nothing changed");
    shelf.0.borrow_mut().current = Some(PresetRef {
        kind: PresetKind::Factory,
        name: "Init".into(),
    });
    shelf.changed();
    native.tick();
    native.tick();
    let posted = got(&mut native);
    assert!(
        matches!(&posted[..], [NativeMessage::Presets { .. }]),
        "{posted:?}"
    );
}
