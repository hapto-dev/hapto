//! A parameter's menu as the page asks for it: Learn and Forget, which the
//! editor runs through the plugin's learn, then the page's own items. It is
//! the host's menu where the host offers one, with the host's items first,
//! and the system's menu elsewhere. A page that draws its own menu gets the
//! same items, the host's included.

use std::rc::Rc;

use hapto_bridge::{LearnReading, LearnState, MenuCall, MenuChoice};
use hapto_host::{ContextMenu, MenuItem};
use hapto_params::ParamId;

use crate::LearnTexts;
use crate::native::ParamLearn;

/// The `id` of the item that arms learn on the parameter.
const LEARN: &str = "hapto:learn";
/// The `id` of the item that forgets the parameter's controller.
const FORGET: &str = "hapto:forget";
/// The prefix of the `id` of each of the page's own items, which keeps them
/// apart from Hapto's and the host's.
const PAGE: &str = "page:";

/// Where a parameter's menu pops up.
pub(crate) trait Popups {
    /// Returns `param`'s menu: the host's where the host offers one, and the
    /// system's elsewhere. Returns `None` while there is neither, as before
    /// the editor opens.
    fn menu(&self, param: ParamId) -> Option<ContextMenu>;
}

/// Popups shared by the native side and the editor that sets them.
pub(crate) type SharedPopups = Rc<dyn Popups>;

/// The parameters' menus, which answer the page's requests about them.
pub(crate) struct ParamMenus {
    learn: ParamLearn,
    texts: Option<LearnTexts>,
    popups: SharedPopups,
}

impl ParamMenus {
    /// Menus that run Learn and Forget through `learn`, labelled with
    /// `texts` where the plugin set them, and pop up in `popups`.
    pub(crate) fn new(learn: ParamLearn, texts: Option<LearnTexts>, popups: SharedPopups) -> Self {
        ParamMenus {
            learn,
            texts,
            popups,
        }
    }

    /// Answers one of the page's requests about a parameter's menu. A menu
    /// with no items doesn't pop up.
    pub(crate) fn answer(&self, call: MenuCall) {
        match call {
            MenuCall::Open {
                param,
                x,
                y,
                items,
                choice,
            } => {
                let Some(menu) = self.popups.menu(param) else {
                    return;
                };
                let mut ours = self.learn_items(param);
                let page: Vec<MenuItem> = items.into_iter().map(own).collect();
                if !ours.is_empty() && !page.is_empty() {
                    ours.push(MenuItem::Separator);
                }
                ours.extend(page);
                if ours.is_empty() && menu.items().is_empty() {
                    return;
                }
                menu.popup(x, y, &ours, self.runner(param, choice));
            }
            MenuCall::List { param, list } => {
                let mut items = self
                    .popups
                    .menu(param)
                    .map(|menu| menu.items())
                    .unwrap_or_default();
                let ours = self.learn_items(param);
                if !items.is_empty() && !ours.is_empty() {
                    items.push(MenuItem::Separator);
                }
                items.extend(ours);
                list.send(items.into_iter().map(page_item).collect());
            }
            MenuCall::Choose { param, item } => {
                if !run_ours(&self.learn, param, &item)
                    && let Some(menu) = self.popups.menu(param)
                {
                    menu.choose(&item);
                }
            }
        }
    }

    /// Returns Learn and Forget for `param`, or none where learn can't drive
    /// it or can't be read now. Learn is checked while it waits for a
    /// controller, and choosing it then stops the wait. Forget can be chosen
    /// while a controller drives the parameter or learn waits for one.
    fn learn_items(&self, param: ParamId) -> Vec<MenuItem> {
        let Some(LearnReading { state, controller }) = self.learn.read(param) else {
            return Vec::new();
        };
        if state == LearnState::Unavailable {
            return Vec::new();
        }
        let LearnTexts { learn, forget } = self.labels(controller.as_deref());
        vec![
            MenuItem::Item {
                id: LEARN.to_owned(),
                text: learn,
                enabled: true,
                checked: state == LearnState::Armed,
            },
            MenuItem::Item {
                id: FORGET.to_owned(),
                text: forget,
                enabled: state != LearnState::Off,
                checked: false,
            },
        ]
    }

    /// Returns the labels of Learn and Forget for a parameter that
    /// `controller` drives, if one does. Only Hapto's own Forget names the
    /// controller, because the name is in English, and the plugin's labels
    /// may be in another language.
    fn labels(&self, controller: Option<&str>) -> LearnTexts {
        if let Some(texts) = &self.texts {
            return texts.clone();
        }
        let forgotten = controller.unwrap_or("MIDI controller");
        LearnTexts {
            learn: "Learn MIDI controller".to_owned(),
            forget: format!("Forget {forgotten}"),
        }
    }

    /// Returns what runs the item `id` that the user chose in `param`'s menu:
    /// Learn and Forget through learn, and the page's own items through
    /// `choice`, which tells the page.
    fn runner(&self, param: ParamId, choice: MenuChoice) -> impl FnMut(&str) + 'static {
        let learn = self.learn.clone();
        let mut choice = Some(choice);
        move |id: &str| {
            if run_ours(&learn, param, id) {
                return;
            }
            if let (Some(id), Some(choice)) = (id.strip_prefix(PAGE), choice.take()) {
                choice.send(id.to_owned());
            }
        }
    }
}

/// Runs Hapto's own item `id` on `param`, and returns whether it was one.
fn run_ours(learn: &ParamLearn, param: ParamId, id: &str) -> bool {
    match id {
        LEARN => learn.learn_or_cancel(param),
        FORGET => learn.forget(param),
        _ => return false,
    }
    true
}

/// Returns the page's `item` as a menu's item, with each `id` marked as the
/// page's.
fn own(item: hapto_bridge::MenuItem) -> MenuItem {
    match item {
        hapto_bridge::MenuItem::Item {
            id,
            text,
            enabled,
            checked,
        } => MenuItem::Item {
            id: format!("{PAGE}{id}"),
            text,
            enabled,
            checked,
        },
        hapto_bridge::MenuItem::Separator {} => MenuItem::Separator,
        hapto_bridge::MenuItem::Submenu { text, items } => MenuItem::Submenu {
            text,
            items: items.into_iter().map(own).collect(),
        },
    }
}

/// Returns a menu's `item` as the protocol carries it, with its `id` as it
/// is.
pub(crate) fn page_item(item: MenuItem) -> hapto_bridge::MenuItem {
    match item {
        MenuItem::Item {
            id,
            text,
            enabled,
            checked,
        } => hapto_bridge::MenuItem::Item {
            id,
            text,
            enabled,
            checked,
        },
        MenuItem::Separator => hapto_bridge::MenuItem::Separator {},
        MenuItem::Submenu { text, items } => hapto_bridge::MenuItem::Submenu {
            text,
            items: items.into_iter().map(page_item).collect(),
        },
    }
}

/// The popups of a page with neither the host's menus nor the system's, for
/// tests.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct NoPopups;

#[cfg(test)]
impl Popups for NoPopups {
    fn menu(&self, _param: ParamId) -> Option<ContextMenu> {
        None
    }
}
