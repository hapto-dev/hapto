//! The suite's checks of `ProgramList`: that `ResourceList`'s entry keeps
//! its defaults, that a link in `ChannelList` reaches it, that its entries
//! follow its schema, and that its pages and its `totalCount` agree with the
//! whole list.
//!
//! The suite gets each collection that a link names by the link's `resId`,
//! up to eight, and checks the entries and the pages of the first. A device
//! that neither lists `ProgramList` in `ResourceList` nor links to it gets
//! the four checks skipped.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde_json::Value;

use super::ask::{Asked, Watch};
use super::{LARGE, Rule, named, requires_res_id, schema};
use crate::conformance::{Outcome, Port, Suite};
use crate::property::Header;

const DEFAULTS: Rule = (
    "ResourceList's entry for ProgramList keeps requireResId and canPaginate true, as the \
     ProgramList specification sets them",
    "the common rules for Property Exchange, sections 8.5, 8.6.2 and 14.3",
);
const LINK: Rule = (
    "A link in ChannelList reaches ProgramList, which ResourceList lists, and a Get with the \
     link's resId gets the list",
    "the ProgramList specification, section 2.1, the Foundational Resources for Property \
     Exchange, section 4.5, and the common rules for Property Exchange, section 14",
);
const ENTRIES: Rule = (
    "Each ProgramList entry follows its schema, with a title that isn't empty, a bankPC of three \
     numbers from 0 to 127, and categories and tags that aren't empty",
    "the ProgramList specification, section 2.2, its published schema, and the common rules for \
     Property Exchange, section 8.3",
);
const PAGES: Rule = (
    "A Get of ProgramList carries a totalCount that counts its entries, and a page that offset \
     and limit ask for holds the entries at those places",
    "the common rules for Property Exchange, section 8.6.2",
);

/// The most collections whose links the suite follows, so a device with
/// many costs a bounded number of Gets.
const COLLECTIONS: usize = 8;

/// Returns the pages that the suite asks for, as an offset and a limit, from
/// a list of `len` entries: the first entry, the two after it, and one past
/// the end.
fn pages(len: usize) -> [(usize, usize); 3] {
    [(0, 1), (1, 2), (len, 1)]
}

impl<P: Port + ?Sized> Suite<'_, P> {
    /// Runs the checks of `ProgramList`, with `ResourceList`'s entries and
    /// `ChannelList`'s data, if each came.
    pub(super) fn program_list(
        &mut self,
        watch: &mut Watch,
        list: Option<&[Value]>,
        channels: Option<&Value>,
    ) {
        let Some(list) = list else {
            return self.skip_programs("ResourceList didn't come back");
        };
        let entry = named(list, "ProgramList");
        let links = channels.map(|channels| links_to(channels, "ProgramList"));
        let linked = links.as_ref().is_some_and(|links| !links.is_empty());
        if entry.is_none() && !linked {
            return self.skip_programs("the device doesn't serve ProgramList");
        }
        // The ProgramList specification sets both by default.
        let needs_id = entry.is_none_or(requires_res_id);
        let pages = entry
            .and_then(|entry| entry.get("canPaginate"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let defaults = match (entry, needs_id, pages) {
            (None, ..) => Outcome::Skipped("ResourceList doesn't list ProgramList".into()),
            (Some(_), true, true) => Outcome::Passed,
            (Some(_), needs_id, _) => {
                let flag = if needs_id {
                    "canPaginate"
                } else {
                    "requireResId"
                };
                Outcome::Warned(format!("{flag} is false"))
            }
        };
        self.record(DEFAULTS.0, DEFAULTS.1, defaults);
        let ids: Vec<Option<String>> = match (links, needs_id) {
            (Some(links), _) if !links.is_empty() => links,
            (_, false) => alloc::vec![None],
            _ => Vec::new(),
        };
        let mut got = Vec::new();
        for id in ids.iter().take(COLLECTIONS) {
            got.push((id.clone(), self.get_programs(watch, id.as_deref(), None)));
        }
        let link = match (entry, channels, linked) {
            (None, ..) => Outcome::Failed(
                "ChannelList links ProgramList, which ResourceList doesn't list".into(),
            ),
            (Some(_), None, _) => Outcome::Skipped("ChannelList didn't come back".into()),
            (Some(_), Some(_), false) => {
                Outcome::Warned("no ChannelList entry links ProgramList".into())
            }
            (Some(_), Some(_), true) => reached(&got),
        };
        self.record(LINK.0, LINK.1, link);
        self.check_list(watch, got.first(), pages);
    }

    /// Checks the entries of the list that the first link's Get got, and its
    /// pages unless `pages` is false, as `ResourceList` may say.
    fn check_list(
        &mut self,
        watch: &mut Watch,
        first: Option<&(Option<String>, Asked)>,
        pages: bool,
    ) {
        let Some((id, first)) = first else {
            let reason = "the suite had no resId to get ProgramList with";
            self.record(ENTRIES.0, ENTRIES.1, Outcome::Skipped(reason.into()));
            self.record(PAGES.0, PAGES.1, Outcome::Skipped(reason.into()));
            return;
        };
        // A list that didn't come fails the check of the link alone.
        let whole = first.json();
        let entries = match &whole {
            Ok(whole) => {
                schema::program_list(whole).map_or_else(Outcome::Failed, |()| Outcome::Passed)
            }
            Err(problem) => Outcome::Skipped(format!("the list didn't come: {problem}")),
        };
        self.record(ENTRIES.0, ENTRIES.1, entries);
        let paged = match (pages, whole) {
            (false, _) => {
                Outcome::Skipped("ResourceList says that ProgramList has no pages".into())
            }
            (true, Err(problem)) => Outcome::Skipped(format!("the list didn't come: {problem}")),
            (true, Ok(whole)) => {
                let total = first
                    .reply
                    .as_ref()
                    .and_then(|(header, _)| header.total_count);
                self.check_pages(watch, id.as_deref(), &whole, total)
            }
        };
        self.record(PAGES.0, PAGES.1, paged);
    }

    /// Records the four checks as skipped, for `reason`.
    fn skip_programs(&mut self, reason: &str) {
        for (rule, source) in [DEFAULTS, LINK, ENTRIES, PAGES] {
            self.record(rule, source, Outcome::Skipped(reason.to_string()));
        }
    }

    /// Gets `ProgramList` with the `resId` `id`, if any, and a page of
    /// `(offset, limit)`, if any.
    fn get_programs(
        &mut self,
        watch: &mut Watch,
        id: Option<&str>,
        page: Option<(usize, usize)>,
    ) -> Asked {
        let mut header = Header::request("ProgramList");
        header.res_id = id.map(String::from);
        if let Some((offset, limit)) = page {
            header.offset = u32::try_from(offset).ok();
            header.limit = u32::try_from(limit).ok();
        }
        self.ask(watch, &header, LARGE)
    }

    /// Checks that the whole list's `total` counts `whole`'s entries, and
    /// that each page that the suite asks for holds the entries at its
    /// places, with the same `totalCount`.
    ///
    /// The common rules say nothing of a page that starts past the end, so a
    /// refusal of one is a warning, but a reply of status 200 to it still
    /// needs no entry and the same `totalCount`.
    fn check_pages(
        &mut self,
        watch: &mut Watch,
        id: Option<&str>,
        whole: &Value,
        total: Option<u32>,
    ) -> Outcome {
        let entries = whole.as_array().map_or(&[][..], Vec::as_slice);
        let len = entries.len();
        let counted = |total: Option<u32>| total.and_then(|total| usize::try_from(total).ok());
        if counted(total) != Some(len) {
            return Outcome::Failed(format!(
                "the whole list of {len} entries came with totalCount {total:?}"
            ));
        }
        let mut refused = None;
        for (offset, limit) in pages(len) {
            let asked = self.get_programs(watch, id, Some((offset, limit)));
            let page = match asked.json() {
                Ok(page) => page,
                Err(problem) if offset >= len && asked.status().is_some() => {
                    refused = Some(format!(
                        "offset {offset}, past the end, and limit {limit}: {problem}"
                    ));
                    continue;
                }
                Err(problem) => {
                    return Outcome::Failed(format!(
                        "offset {offset} and limit {limit}: {problem}"
                    ));
                }
            };
            let total = asked
                .reply
                .as_ref()
                .and_then(|(header, _)| header.total_count);
            let end = offset.saturating_add(limit).min(len);
            let expected = entries.get(offset.min(len)..end).unwrap_or_default();
            if counted(total) != Some(len) {
                return Outcome::Failed(format!(
                    "offset {offset} and limit {limit} came with totalCount {total:?}, not {len}"
                ));
            }
            if page.as_array().map(Vec::as_slice) != Some(expected) {
                return Outcome::Failed(format!(
                    "offset {offset} and limit {limit} didn't get entries {offset} to {end} of \
                     the whole list"
                ));
            }
        }
        refused.map_or(Outcome::Passed, Outcome::Warned)
    }
}

/// Returns the `resId` of each distinct link to `resource` among
/// `ChannelList`'s entries, `None` for a link without one, in the order that
/// they come.
pub(super) fn links_to(channels: &Value, resource: &str) -> Vec<Option<String>> {
    let mut ids = Vec::new();
    let links = channels
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("links")?.as_array())
        .flatten();
    for link in links {
        if link.get("resource").and_then(Value::as_str) != Some(resource) {
            continue;
        }
        let id = link.get("resId").and_then(Value::as_str).map(String::from);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// Returns `Passed` when each Get by a link's `resId` got a list, or
/// `Failed` for the first that didn't.
pub(super) fn reached(got: &[(Option<String>, Asked)]) -> Outcome {
    for (id, asked) in got {
        let problem = match asked.json() {
            Ok(Value::Array(_)) => continue,
            Ok(_) => "the data isn't an array".to_string(),
            Err(problem) => problem,
        };
        let id = id.as_deref().unwrap_or("none");
        return Outcome::Failed(format!("the Get with resId {id}: {problem}"));
    }
    Outcome::Passed
}
