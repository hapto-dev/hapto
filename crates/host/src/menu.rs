//! A parameter's context menu as an editor pops it up: the host's own menu
//! for the parameter where the host offers one, as VST3's
//! `IComponentHandler3` does, and the system's menu elsewhere.

use std::rc::Rc;

use hapto_params::ParamId;

/// The host's menus for the plugin's parameters, which an editor takes from
/// its [`ParentWindow`](crate::ParentWindow) as it opens and keeps while it is
/// open. A VST3 host that offers `IComponentHandler3` has them, and no other
/// host does.
///
/// # Examples
///
/// ```
/// use hapto_host::{MenuItem, ParentWindow};
/// use hapto_params::ParamId;
///
/// /// Pops `param`'s menu up with a Reset of the editor's own after the
/// /// host's items, and returns whether the host offered one. `chosen` is
/// /// called with the id of each of the editor's items that the user chooses.
/// fn popup(parent: &ParentWindow, param: ParamId, chosen: impl FnMut(&str) + 'static) -> bool {
///     let Some(menu) = parent.host_menus().and_then(|menus| menus.menu(param)) else {
///         return false;
///     };
///     let item = MenuItem::Item {
///         id: "reset".to_owned(),
///         text: "Reset".to_owned(),
///         enabled: true,
///         checked: false,
///     };
///     menu.popup(10.0, 20.0, &[item], chosen);
///     true
/// }
/// ```
#[derive(Clone)]
pub struct HostMenus(Rc<dyn Menus>);

/// What makes the host's menu for one parameter, which each format that has
/// host menus gives. Plumbing, public so that an editor's tests can fake a
/// host's menus.
#[doc(hidden)]
pub trait Menus {
    /// Returns the host's menu for `param`, or `None` where the host has
    /// none for it.
    fn menu(&self, param: ParamId) -> Option<ContextMenu>;
}

impl HostMenus {
    /// The menus that `menus` makes.
    #[doc(hidden)]
    pub fn new(menus: impl Menus + 'static) -> Self {
        HostMenus(Rc::new(menus))
    }

    /// Returns the host's menu for `param`, or `None` where the host has none
    /// for it, such as after the host removed the editor's view.
    pub fn menu(&self, param: ParamId) -> Option<ContextMenu> {
        self.0.menu(param)
    }
}

impl std::fmt::Debug for HostMenus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HostMenus").finish_non_exhaustive()
    }
}

/// One parameter's context menu: the host's own menu for the parameter, with
/// the host's items, or the system's menu, which has none of its own. An
/// editor reads the menu's items to draw a menu of its own, or pops the menu
/// up with its own items added.
///
/// # Examples
///
/// ```
/// use hapto_host::{ContextMenu, MenuItem};
///
/// /// Returns the labels of the menu's own items, for a menu that the
/// /// editor draws.
/// fn labels(menu: &ContextMenu) -> Vec<String> {
///     let label = |item| match item {
///         MenuItem::Item { text, .. } | MenuItem::Submenu { text, .. } => Some(text),
///         MenuItem::Separator => None,
///     };
///     menu.items().into_iter().filter_map(label).collect()
/// }
/// ```
pub struct ContextMenu(Box<dyn Menu>);

/// One item of a parameter's menu: one of the menu's own, which
/// [`ContextMenu::items`] returns, or one that an editor adds with
/// [`ContextMenu::popup`].
///
/// # Examples
///
/// ```
/// use hapto_host::MenuItem;
///
/// // A Reset that the user can choose, in a submenu, under a line.
/// let reset = MenuItem::Item {
///     id: "reset".to_owned(),
///     text: "Reset".to_owned(),
///     enabled: true,
///     checked: false,
/// };
/// let more = MenuItem::Submenu {
///     text: "More".to_owned(),
///     items: vec![MenuItem::Separator, reset],
/// };
/// assert!(matches!(more, MenuItem::Submenu { items, .. } if items.len() == 2));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuItem {
    /// One that a user can choose.
    Item {
        /// Its id, which the side that made it reads back when the user
        /// chooses it.
        id: String,
        /// Its label.
        text: String,
        /// Whether a user can choose it.
        enabled: bool,
        /// Whether it shows a check mark.
        checked: bool,
    },
    /// A line between items.
    Separator,
    /// A submenu.
    Submenu {
        /// Its label.
        text: String,
        /// Its items.
        items: Vec<MenuItem>,
    },
}

/// What a format's or a system's menu for one parameter does, as
/// [`ContextMenu`] says. Plumbing, as [`Menus`] is.
#[doc(hidden)]
pub trait Menu {
    /// Returns the menu's own items.
    fn items(&self) -> Vec<MenuItem>;

    /// Runs the menu's own item `id`, and returns whether it was one.
    fn choose(&self, id: &str) -> bool;

    /// Pops the menu up at `x`, `y` with `items` after its own.
    fn popup(self: Box<Self>, x: f64, y: f64, items: &[MenuItem], chosen: Chosen);
}

/// What takes the `id` of each of the editor's items that a user chooses.
#[doc(hidden)]
pub type Chosen = Box<dyn FnMut(&str)>;

impl ContextMenu {
    /// The menu that `menu` is.
    #[doc(hidden)]
    pub fn new(menu: impl Menu + 'static) -> Self {
        ContextMenu(Box::new(menu))
    }

    /// Returns the menu's own items, in its order, which only a host's menu
    /// has. Each item's `id` is the one that [`choose`](Self::choose) takes.
    pub fn items(&self) -> Vec<MenuItem> {
        self.0.items()
    }

    /// Runs the menu's own item `id`, as [`items`](Self::items) named it, and
    /// returns whether it was one.
    pub fn choose(&self, id: &str) -> bool {
        self.0.choose(id)
    }

    /// Pops the menu up at `x`, `y`, in logical pixels from the editor's top
    /// left corner, with `items` after the menu's own. The menu runs its own
    /// items, and `chosen` is called with the `id` of each item of `items`
    /// that the user chooses.
    ///
    /// A system's menu and most hosts' menus return once the menu closes,
    /// and run a message loop of their own while it is up, so the host's
    /// calls arrive inside. Others return while the menu is still up, and
    /// call `chosen` later.
    pub fn popup(self, x: f64, y: f64, items: &[MenuItem], chosen: impl FnMut(&str) + 'static) {
        self.0.popup(x, y, items, Box::new(chosen));
    }
}

impl std::fmt::Debug for ContextMenu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextMenu").finish_non_exhaustive()
    }
}

/// The ids of the items that an editor adds to a menu, each under the tag
/// that the menu hands back when the user chooses the item. Tags count up
/// from one past `after`, because a tag of 0 names no item, and a host's own
/// items may hold the tags up to `after`. The default tags start at 1.
#[cfg_attr(
    not(any(
        test,
        feature = "vst3",
        all(hapto_editor, any(windows, target_os = "macos"))
    )),
    expect(
        dead_code,
        reason = "only VST3's menus and the system's number their items"
    )
)]
#[derive(Debug, Default)]
pub(crate) struct Tags<Id> {
    after: usize,
    ids: Vec<Id>,
}

#[cfg_attr(
    not(any(
        test,
        feature = "vst3",
        all(hapto_editor, any(windows, target_os = "macos"))
    )),
    expect(dead_code, reason = "as for the type")
)]
impl<Id> Tags<Id> {
    /// Tags that start one past `after`.
    #[cfg_attr(
        not(any(test, feature = "vst3")),
        expect(dead_code, reason = "only a VST3 host's menu has tags of its own")
    )]
    pub(crate) fn after(after: usize) -> Self {
        Tags {
            after,
            ids: Vec::new(),
        }
    }

    /// Adds the item `id`, and returns its tag.
    pub(crate) fn add(&mut self, id: Id) -> usize {
        self.ids.push(id);
        self.after.saturating_add(self.ids.len())
    }

    /// Returns the `id` of the item whose tag is `tag`, or `None` for a tag
    /// that names none of the items added.
    pub(crate) fn id(&self, tag: usize) -> Option<&Id> {
        let place = tag.checked_sub(self.after)?.checked_sub(1)?;
        self.ids.get(place)
    }
}

#[cfg(test)]
mod tests {
    use super::Tags;

    #[test]
    fn a_tag_names_the_item_it_was_given_for_and_no_other() {
        let mut tags = Tags::after(4);
        assert_eq!(tags.add("learn"), 5);
        assert_eq!(tags.add("forget"), 6);
        assert_eq!(tags.id(5), Some(&"learn"));
        assert_eq!(tags.id(6), Some(&"forget"));
        assert_eq!(tags.id(4), None, "a host's tag");
        assert_eq!(tags.id(7), None);
        assert_eq!(Tags::<&str>::default().id(0), None, "no item");
    }
}
