//! The table the audio thread looks messages up in.

// Audio-path code: a panic here ends a host, so indexing, unwrap, expect,
// panic and unchecked arithmetic are refused, and a site that is provably
// safe says why in an `#[expect]`.
#![cfg_attr(
    not(test),
    deny(
        clippy::indexing_slicing,
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::arithmetic_side_effects
    )
)]

use std::sync::Arc;

use hapto_params::{ParamId, ParamRef};

use crate::last_write::LastWrite;
use crate::parse::Message;
use crate::remap::Fates;
use crate::source::key;
use crate::target::Staging;
use crate::{Curve, Mapping, SharedControllers};

/// Where a slot's value goes.
#[derive(Debug, Clone)]
pub(crate) enum Route {
    /// A parameter's store, as a learned write.
    Param(ParamId),
    /// A parameter's store, as a learned write that the host hears
    /// ([`Config::tell_host`](crate::Config::tell_host)).
    Told(ParamId),
    /// A UI-tier target's staging slot, which the table owns while it can
    /// reach it, so a block in flight never writes one that is gone.
    Staged(Arc<Staging>),
    /// A parameter made at run time, which no set holds: the table holds
    /// its store, so the audio thread writes it with no set. A replaced
    /// table drops on the UI thread, as the snapshot's module says, so the
    /// audio thread never lets a store go.
    RunTime(ParamRef),
}

/// One mapping, as the audio thread reads it.
#[derive(Debug, Clone)]
struct Slot {
    key: u64,
    route: Route,
    /// Where the audio thread keeps the last value that it writes.
    last: Arc<LastWrite>,
    curve: Curve,
    coarse: bool,
}

/// Every mapping of a target that takes values, sorted by kind, number, group
/// and channel, "any" first, what remaps make of each message, and the
/// controllers that stay in the block. Built on the UI thread and never
/// changed after.
#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    slots: Box<[Slot]>,
    fates: Fates,
    shared: SharedControllers,
}

impl Table {
    pub(crate) fn new<'a>(
        mappings: impl IntoIterator<Item = (Route, Arc<LastWrite>, &'a Mapping)>,
        fates: Fates,
        shared: SharedControllers,
    ) -> Self {
        let mut slots: Vec<Slot> = mappings
            .into_iter()
            .map(|(route, last, mapping)| Slot {
                key: mapping.source.key(),
                route,
                last,
                curve: mapping.curve,
                coarse: mapping.coarse,
            })
            .collect();
        // Stable, so slots with one key keep the order they came in.
        slots.sort_by_key(|slot| slot.key);
        Table {
            slots: slots.into_boxed_slice(),
            fates,
            shared,
        }
    }

    /// What remaps make of each message.
    pub(crate) fn fates(&self) -> &Fates {
        &self.fates
    }

    /// The controllers that stay in the block whatever learn does with them.
    pub(crate) fn shared(&self) -> &SharedControllers {
        &self.shared
    }

    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// Hands every mapping `message` drives to `write`, with the target's
    /// 0..1, and keeps that as the target's last value, one that follows
    /// `program_changes` Program Changes. It takes four binary searches, one
    /// per way a source can name the message's group and channel.
    /// Allocation-free.
    pub(crate) fn dispatch(
        &self,
        message: &Message,
        program_changes: u64,
        mut write: impl FnMut(&Route, f64),
    ) {
        if self.slots.is_empty() {
            return;
        }
        for key in keys(message) {
            let start = self.slots.partition_point(|slot| slot.key < key);
            for slot in self
                .slots
                .iter()
                .skip(start)
                .take_while(|slot| slot.key == key)
            {
                if let Some(value) = message.value.normalized(slot.coarse) {
                    let value = slot.curve.apply(value);
                    slot.last
                        .keep(value, program_changes, || write(&slot.route, value));
                }
            }
        }
    }

    /// Returns whether any mapping matches `message`, even one that gets no
    /// value from it, such as a fine NRPN mapping from a high byte alone.
    pub(crate) fn matches(&self, message: &Message) -> bool {
        keys(message).iter().any(|key| {
            self.slots
                .binary_search_by_key(key, |slot| slot.key)
                .is_ok()
        })
    }
}

/// Returns the key of each source that `message` matches, one per way a
/// source can name its group and channel.
fn keys(message: &Message) -> [u64; 4] {
    let (group, channel) = (Some(message.group), Some(message.channel));
    [
        (group, channel),
        (group, None),
        (None, channel),
        (None, None),
    ]
    .map(|(group, channel)| key(message.control, group, channel))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use hapto_params::{Kind, ParamDecl, ParamSet, ParamSetBuilder};
    use proptest::prelude::*;
    use proptest::test_runner::FileFailurePersistence;

    use super::*;
    use crate::parse::Value;
    use crate::{Control, Source};

    const TARGETS: usize = 24;

    fn set() -> Arc<ParamSet> {
        let mut builder = ParamSetBuilder::new();
        for index in 0..TARGETS {
            let key: &'static str = Box::leak(format!("p{index}").into_boxed_str());
            builder
                .add(ParamDecl::new(key, key, Kind::Bool, 0.0))
                .expect("valid");
        }
        builder.build()
    }

    /// Edge numbers, few enough that sources and messages meet often.
    fn control() -> impl Strategy<Value = Control> {
        let seven = prop::sample::select(vec![0_u8, 1, 64, 127]);
        let fourteen = prop::sample::select(vec![0_u16, 1, 127, 128, 8192, 16383]);
        prop_oneof![
            seven.clone().prop_map(Control::Cc),
            fourteen.prop_map(Control::Nrpn),
            seven.prop_map(Control::Note),
        ]
    }

    fn field() -> impl Strategy<Value = Option<u8>> {
        prop_oneof![
            Just(None),
            prop::sample::select(vec![0_u8, 1, 15]).prop_map(Some)
        ]
    }

    fn source() -> impl Strategy<Value = Source> {
        (control(), field(), field()).prop_map(|(control, group, channel)| Source {
            control,
            group,
            channel,
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            failure_persistence: Some(Box::new(FileFailurePersistence::Direct(
                "tests/table.proptest-regressions",
            ))),
            ..ProptestConfig::default()
        })]

        /// The four binary searches find exactly the targets a scan of
        /// every mapping finds, each once.
        #[test]
        fn the_lookup_finds_what_a_scan_finds(
            sources in proptest::collection::vec(source(), 0..TARGETS),
            control in control(),
            group in prop::sample::select(vec![0_u8, 1, 15]),
            channel in prop::sample::select(vec![0_u8, 1, 15]),
        ) {
            let set = set();
            let mappings: Vec<(ParamId, Mapping)> = set
                .ids()
                .zip(&sources)
                .map(|(id, &source)| (id, Mapping::new(source)))
                .collect();
            let routes = mappings
                .iter()
                .map(|(id, mapping)| (Route::Param(*id), Arc::default(), mapping));
            let table = Table::new(routes, Fates::default(), SharedControllers::new());
            let message = Message { control, group, channel, value: Value::Seven(127) };
            let mut found = Vec::new();
            table.dispatch(&message, 0, |route, value| {
                assert_eq!(value, 1.0);
                let Route::Param(target) = route else {
                    panic!("only parameters here");
                };
                found.push(*target);
            });
            found.sort();
            let meets = |field: Option<u8>, wanted: u8| field.is_none_or(|field| field == wanted);
            let scanned: Vec<ParamId> = mappings
                .iter()
                .filter(|(_, mapping)| {
                    let source = mapping.source;
                    source.control == control
                        && meets(source.group, group)
                        && meets(source.channel, channel)
                })
                .map(|(id, _)| *id)
                .collect();
            prop_assert_eq!(table.matches(&message), !scanned.is_empty());
            prop_assert_eq!(found, scanned);
        }
    }
}
