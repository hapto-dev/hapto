//! The suite's checks of the controller lists: that a link in `ChannelList`
//! reaches `ChCtrlList`, that the entries of `ChCtrlList` and `AllCtrlList`
//! follow their schemas and rules, and that each `ctrlMapId` that they name
//! gets a `CtrlMapList`.
//!
//! The suite gets each collection that a link to `ChCtrlList` names, up to
//! eight, `AllCtrlList` when `ResourceList` lists it, and the map of each
//! `ctrlMapId`, up to eight. A device that lists neither `ChCtrlList` nor
//! `AllCtrlList`, and doesn't link to `ChCtrlList`, gets the three checks
//! skipped.

use alloc::collections::BTreeSet;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::Value;

use super::ask::{Asked, Watch};
use super::programs::{links_to, reached};
use super::{LARGE, Rule, named, schema};
use crate::conformance::{Outcome, Port, Suite};
use crate::property::Header;

const CTRL_LINK: Rule = (
    "A link in ChannelList reaches ChCtrlList, which ResourceList lists, and a Get with the \
     link's resId gets the list",
    "the Controller Resources, sections 3 and 3.4, and the common rules for Property \
     Exchange, section 14",
);
const CTRL_ENTRIES: Rule = (
    "Each entry of ChCtrlList and AllCtrlList follows its schema, AllCtrlList's with a \
     channel, names each controller once on a channel unless one entry sends it and the \
     other reads it, gives the ctrlIndex that its ctrlType takes, a paramPath that is a \
     JSON Pointer of 256 bytes at most, a ctrlMapId of a to z, 0 to 9 and _, and a minMax \
     in order and not with a stepCount, and names a ctrlMapId with valueSelect",
    "the Controller Resources, sections 2.1.1 to 2.1.3 and 3.1, and their published schemas",
);
const CTRL_MAPS: Rule = (
    "Each ctrlMapId that the controller lists name gets a CtrlMapList, which ResourceList \
     lists, that follows its schema",
    "the Controller Resources, sections 2.1.1 and 4, and the common rules for Property \
     Exchange, section 14",
);

/// The most collections and maps whose Gets the suite sends, so a device
/// with many costs a bounded number of Gets.
const MOST: usize = 8;

/// The kinds of controller that a list may name without a `ctrlIndex`.
const NO_INDEX: &[&str] = &["chPress", "pPress", "pBend", "pnp"];

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Runs the checks of the controller lists, with `ResourceList`'s
    /// entries and `ChannelList`'s data, if each came.
    pub(super) fn controller_lists(
        &mut self,
        watch: &mut Watch,
        list: Option<&[Value]>,
        channels: Option<&Value>,
    ) {
        let Some(list) = list else {
            return self.skip_controllers("ResourceList didn't come back");
        };
        let per_channel = named(list, "ChCtrlList");
        let all = named(list, "AllCtrlList");
        let links = channels.map(|channels| links_to(channels, "ChCtrlList"));
        let linked = links.as_ref().is_some_and(|links| !links.is_empty());
        if per_channel.is_none() && all.is_none() && !linked {
            return self.skip_controllers("the device doesn't serve the controller lists");
        }
        let mut got = Vec::new();
        for id in links.unwrap_or_default().into_iter().take(MOST) {
            let asked = self.get_list(watch, "ChCtrlList", id.as_deref());
            got.push((id, asked));
        }
        let link = match (per_channel, channels, linked) {
            (None, _, true) => Outcome::Failed(
                "ChannelList links ChCtrlList, which ResourceList doesn't list".into(),
            ),
            (None, _, false) => Outcome::Skipped("ResourceList lists no ChCtrlList".into()),
            (Some(_), None, _) => Outcome::Skipped("ChannelList didn't come back".into()),
            (Some(_), Some(_), false) => {
                Outcome::Warned("no ChannelList entry links ChCtrlList".into())
            }
            (Some(_), Some(_), true) => reached(&got),
        };
        self.record(CTRL_LINK.0, CTRL_LINK.1, link);
        let mut lists: Vec<(bool, Value)> = got
            .iter()
            .filter_map(|(_, asked)| asked.json().ok())
            .map(|data| (false, data))
            .collect();
        if all.is_some() {
            match self.get_list(watch, "AllCtrlList", None).json() {
                Ok(data) => lists.push((true, data)),
                Err(problem) => {
                    let failed = format!("AllCtrlList didn't come: {problem}");
                    self.record(CTRL_ENTRIES.0, CTRL_ENTRIES.1, Outcome::Failed(failed));
                    return self.check_maps(watch, list, &lists);
                }
            }
        }
        let entries = match lists.as_slice() {
            [] => Outcome::Skipped("no controller list came back".into()),
            lists => entries_outcome(lists),
        };
        self.record(CTRL_ENTRIES.0, CTRL_ENTRIES.1, entries);
        self.check_maps(watch, list, &lists);
    }

    /// Gets the map of each distinct `ctrlMapId` in `lists`, up to eight,
    /// and checks it.
    fn check_maps(&mut self, watch: &mut Watch, list: &[Value], lists: &[(bool, Value)]) {
        let ids: BTreeSet<String> = lists
            .iter()
            .filter_map(|(_, data)| data.as_array())
            .flatten()
            .filter_map(|entry| entry.get("ctrlMapId")?.as_str().map(String::from))
            .collect();
        let outcome = if ids.is_empty() {
            Outcome::Skipped("no controller names a ctrlMapId".into())
        } else if named(list, "CtrlMapList").is_none() {
            Outcome::Failed(
                "a controller names a ctrlMapId, but ResourceList lists no CtrlMapList".into(),
            )
        } else {
            let mut outcome = Outcome::Passed;
            for id in ids.iter().take(MOST) {
                let asked = self.get_list(watch, "CtrlMapList", Some(id));
                if let Err(problem) = asked.json().and_then(|data| schema::ctrl_map_list(&data)) {
                    outcome = Outcome::Failed(format!("the map {id}: {problem}"));
                    break;
                }
            }
            outcome
        };
        self.record(CTRL_MAPS.0, CTRL_MAPS.1, outcome);
    }

    /// Records the three checks as skipped, for `reason`.
    fn skip_controllers(&mut self, reason: &str) {
        for (rule, source) in [CTRL_LINK, CTRL_ENTRIES, CTRL_MAPS] {
            self.record(rule, source, Outcome::Skipped(reason.to_string()));
        }
    }

    /// Gets `resource` with the `resId` `id`, if any.
    fn get_list(&mut self, watch: &mut Watch, resource: &str, id: Option<&str>) -> Asked {
        let mut header = Header::request(resource);
        header.res_id = id.map(String::from);
        self.ask(watch, &header, LARGE)
    }
}

/// Returns the outcome of the entries' check of `lists`, each with whether
/// it is `AllCtrlList`: the first broken rule, or a warning for a list that
/// isn't in order of priority, which the lists "should" be.
fn entries_outcome(lists: &[(bool, Value)]) -> Outcome {
    let mut unordered = None;
    for (all, data) in lists {
        let name = if *all { "AllCtrlList" } else { "ChCtrlList" };
        match check_entries(data, *all) {
            Err(problem) => return Outcome::Failed(format!("{name}: {problem}")),
            Ok(false) => unordered = Some(name),
            Ok(true) => {}
        }
    }
    match unordered {
        Some(name) => Outcome::Warned(format!("{name} isn't in order of priority")),
        None => Outcome::Passed,
    }
}

/// Checks the entries of a controller list, `AllCtrlList` if `all`, and
/// returns whether they come in order of priority.
fn check_entries(data: &Value, all: bool) -> Result<bool, String> {
    let entries = data.as_array().ok_or("the data isn't an array")?;
    let mut seen: Vec<(&Value, Option<&Value>, Option<&Value>, &Value)> = Vec::new();
    let mut ordered = true;
    let mut last = 0;
    for (place, entry) in entries.iter().enumerate() {
        let problem = |reason: &str| format!("entry {place}: {reason}");
        schema::controller(entry).map_err(|reason| problem(&reason))?;
        let kind = entry.get("ctrlType").and_then(Value::as_str).unwrap_or("");
        let index = entry.get("ctrlIndex");
        if index.is_none() && !NO_INDEX.contains(&kind) {
            return Err(problem("ctrlIndex is missing"));
        }
        let channel = entry.get("channel");
        if all && channel.is_none() {
            return Err(problem("channel is missing"));
        }
        if let Some(reason) = index.and_then(|index| index_problem(kind, index)) {
            return Err(problem(reason));
        }
        let path = entry.get("paramPath").and_then(Value::as_str);
        if let Some(reason) = path.and_then(pointer_problem) {
            return Err(problem(reason));
        }
        let map_id = entry.get("ctrlMapId").and_then(Value::as_str);
        if map_id.is_some_and(|id| {
            !id.bytes()
                .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
        }) {
            return Err(problem(
                "ctrlMapId has a character other than a to z, 0 to 9 and _",
            ));
        }
        let range = entry.get("minMax").and_then(Value::as_array);
        let ends = range.map(|ends| ends.iter().filter_map(Value::as_u64).collect::<Vec<_>>());
        if let Some([min, max]) = ends.as_deref()
            && min > max
        {
            return Err(problem("minMax gives a minimum past its maximum"));
        }
        if entry.get("minMax").is_some() && entry.get("stepCount").is_some() {
            return Err(problem("it gives both minMax and stepCount"));
        }
        let select = entry.get("typeHint").and_then(Value::as_str) == Some("valueSelect");
        if select && entry.get("ctrlMapId").is_none() {
            return Err(problem("valueSelect names no ctrlMapId"));
        }
        let usage = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("absolute");
        let key = (&entry["ctrlType"], index, channel, entry);
        let twice = seen.iter().any(|&(kind, index, channel, earlier)| {
            let same = (kind, index, channel) == (key.0, key.1, key.2);
            let earlier_usage = |key: &str| {
                earlier
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or("absolute")
            };
            let split = (usage("transmit") == "none" && earlier_usage("recognize") == "none")
                || (usage("recognize") == "none" && earlier_usage("transmit") == "none");
            same && !split
        });
        if twice {
            return Err(problem("it names a controller that an earlier entry names"));
        }
        seen.push(key);
        let priority = entry.get("priority").and_then(Value::as_u64).unwrap_or(6);
        ordered &= priority >= last;
        last = priority;
    }
    Ok(ordered)
}

/// Returns why the numbers of `index` don't fit `kind`, the `ctrlType`, if
/// they don't: one number to 127 for a control change, or two for one of 14
/// bits, the bank and the index of a registered or assignable controller,
/// each to 127, and one number to 255 for a per-note controller.
fn index_problem(kind: &str, index: &Value) -> Option<&'static str> {
    let numbers = index.as_array()?;
    let (counts, most): (&[usize], u64) = match kind {
        "cc" => (&[1, 2], 127),
        "rpn" | "nrpn" => (&[2], 127),
        "pnrc" | "pnac" => (&[1], 255),
        _ => return None,
    };
    if !counts.contains(&numbers.len()) {
        return Some("ctrlIndex holds another count of numbers than its ctrlType takes");
    }
    if numbers
        .iter()
        .any(|number| number.as_u64().is_none_or(|number| number > most))
    {
        return Some("ctrlIndex holds a number past the most that its ctrlType takes");
    }
    None
}

/// Returns why `path` isn't a `paramPath`, if it isn't: a JSON Pointer, which
/// is empty or starts with `/` and writes `~` only as `~0` or `~1`, of at
/// most 256 bytes.
fn pointer_problem(path: &str) -> Option<&'static str> {
    if path.len() > 256 {
        return Some("paramPath is longer than 256 bytes");
    }
    if !path.is_empty() && !path.starts_with('/') {
        return Some("paramPath isn't a JSON Pointer, which starts with /");
    }
    let mut chars = path.chars();
    while let Some(char) = chars.next() {
        if char == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return Some("paramPath has a ~ that isn't ~0 or ~1");
        }
    }
    None
}
