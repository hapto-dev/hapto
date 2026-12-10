//! The host's own parameter menus, through VST3's `IComponentHandler3`: the
//! host's items, read so an editor can draw a menu of its own, and the host's
//! menu popped up with the editor's items added, as JUCE's wrapper does.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use ::vst3::Steinberg::Vst::IContextMenuItem_::Flags_::{
    kIsChecked, kIsDisabled, kIsGroupEnd, kIsGroupStart, kIsSeparator,
};
use ::vst3::Steinberg::Vst::{
    IComponentHandler3, IComponentHandler3Trait, IContextMenu, IContextMenuItem,
    IContextMenuTarget, IContextMenuTargetTrait, IContextMenuTrait,
};
use ::vst3::Steinberg::{IPlugView, int32, kResultFalse, kResultOk, tresult};
use ::vst3::{Class, ComPtr, ComRef, ComWrapper};
use hapto_params::{ParamId, ParamSet};

use super::text::{copy_utf16, read_utf16};
use crate::MenuItem;
use crate::boundary::guard;
use crate::engine::EditorSlot;
use crate::menu::{Chosen, ContextMenu, Menu, Menus, Tags};

/// The prefix of the `id` of each of the host's own items, before its index
/// in the host's menu.
const HOST: &str = "host:";

/// The host's menus for the parameters of one view's editor.
pub(super) struct ViewMenus {
    host: ComPtr<IComponentHandler3>,
    /// The view as the host holds it, which the view clears as it goes, so a
    /// menu is never asked for a view that is gone.
    view: Rc<Cell<*mut IPlugView>>,
    set: Arc<ParamSet>,
    /// The editor's slot, whose scale turns logical pixels into the view's.
    slot: Weak<EditorSlot>,
}

impl ViewMenus {
    /// The menus that `host` offers for the parameters of `set`, shown over
    /// `view`, whose editor is in `slot`.
    pub(super) fn new(
        host: ComPtr<IComponentHandler3>,
        view: Rc<Cell<*mut IPlugView>>,
        set: Arc<ParamSet>,
        slot: &Rc<EditorSlot>,
    ) -> Self {
        ViewMenus {
            host,
            view,
            set,
            slot: Rc::downgrade(slot),
        }
    }
}

impl Menus for ViewMenus {
    fn menu(&self, param: ParamId) -> Option<ContextMenu> {
        let view = self.view.get();
        if view.is_null() {
            return None;
        }
        let id = self.set.host_id(param);
        // SAFETY: `view` is the host's view, which the view clears before it
        // goes, so it is alive. `id` is valid for the call. The host's
        // handler is alive while `host` holds a reference to it.
        let raw = unsafe { self.host.createContextMenu(view, &id) };
        // SAFETY: the host hands over a reference to its menu, or null, and
        // the pointer now holds that reference.
        let menu = unsafe { ComPtr::from_raw(raw) }?;
        let scale = self.slot.upgrade().map_or(1.0, |slot| slot.scale());
        Some(ContextMenu::new(HostMenu { menu, scale }))
    }
}

/// The host's menu for one parameter.
struct HostMenu {
    menu: ComPtr<IContextMenu>,
    /// The view's pixels for each logical pixel.
    scale: f64,
}

impl HostMenu {
    /// Returns how many items the menu has.
    fn count(&self) -> int32 {
        // SAFETY: the menu is alive while `menu` holds a reference.
        unsafe { self.menu.getItemCount() }.max(0)
    }

    /// Returns the host's item at `index`, and the target that runs it, if
    /// the host gives one.
    fn item(&self, index: int32) -> Option<(IContextMenuItem, Option<ComPtr<IContextMenuTarget>>)> {
        let mut item = IContextMenuItem {
            name: [0; 128],
            tag: 0,
            flags: 0,
        };
        let mut target = std::ptr::null_mut();
        // SAFETY: the menu is alive while `menu` holds a reference, and
        // `item` and `target` are valid for writing during the call.
        if unsafe { self.menu.getItem(index, &mut item, &mut target) } != kResultOk {
            return None;
        }
        // SAFETY: a target that the host hands out is null or alive while
        // its menu is. JUCE's host lends it without a reference of its own,
        // so the pointer takes one.
        let target = unsafe { ComRef::from_raw(target) }.map(|target| target.to_com_ptr());
        Some((item, target))
    }
}

impl Menu for HostMenu {
    fn items(&self) -> Vec<MenuItem> {
        let count = self.count();
        // Each open group's label and items, the menu's own at the bottom.
        let mut open: Vec<(String, Vec<MenuItem>)> = vec![(String::new(), Vec::new())];
        for index in 0..count {
            let Some((item, _)) = self.item(index) else {
                continue;
            };
            let flags = item.flags;
            // SAFETY: `name` is the host's NUL-terminated label, 128 units at
            // most.
            let text =
                unsafe { read_utf16(item.name.as_ptr(), item.name.len()) }.unwrap_or_default();
            let has = |flag: int32| flags & flag == flag;
            if has(kIsGroupStart as int32) {
                open.push((text, Vec::new()));
                continue;
            }
            if has(kIsGroupEnd as int32) {
                close_group(&mut open);
                continue;
            }
            let entry = if has(kIsSeparator as int32) {
                MenuItem::Separator {}
            } else {
                MenuItem::Item {
                    id: format!("{HOST}{index}"),
                    text,
                    enabled: !has(kIsDisabled as int32),
                    checked: has(kIsChecked as int32),
                }
            };
            if let Some((_, items)) = open.last_mut() {
                items.push(entry);
            }
        }
        // A group that the host left open ends with the menu.
        while open.len() > 1 {
            close_group(&mut open);
        }
        open.pop().map(|(_, items)| items).unwrap_or_default()
    }

    fn choose(&self, id: &str) -> bool {
        // An index past the menu's end, as a menu that shrank since the
        // page read it has, is never handed to the host.
        let index = id.strip_prefix(HOST).and_then(|index| index.parse().ok());
        let Some(index) = index.filter(|index| (0..self.count()).contains(index)) else {
            return false;
        };
        let Some((item, Some(target))) = self.item(index) else {
            return false;
        };
        let unchoosable = kIsSeparator | kIsGroupStart | kIsGroupEnd | kIsDisabled;
        if item.flags & unchoosable as int32 != 0 {
            return false;
        }
        // SAFETY: the target is alive while `target` holds a reference.
        unsafe { target.executeMenuItem(item.tag) == kResultOk }
    }

    fn popup(self: Box<Self>, x: f64, y: f64, items: &[MenuItem], chosen: Chosen) {
        let count = self.count();
        // The editor's tags start after the host's, because JUCE's host
        // runs the first entry whose tag is the chosen one's.
        let highest = (0..count)
            .filter_map(|index| self.item(index))
            .map(|(item, _)| item.tag);
        let after = usize::try_from(highest.max().unwrap_or(0)).unwrap_or(0);
        let mut tags = Tags::after(after);
        let mut added = Vec::new();
        if count > 0 && !items.is_empty() {
            added.push(entry("", kIsSeparator as int32, None));
        }
        flatten(items, &mut added, &mut tags);
        let target = ComWrapper::new(Target {
            tags,
            chosen: RefCell::new(chosen),
        });
        let Some(target) = target.to_com_ptr::<IContextMenuTarget>() else {
            return;
        };
        for (item, chooses) in &added {
            let target = if *chooses {
                target.as_ptr()
            } else {
                std::ptr::null_mut()
            };
            // SAFETY: the menu is alive, `item` is valid for the call, and the
            // host takes a reference to `target`, which is alive.
            unsafe { self.menu.addItem(item, target) };
        }
        let at = |logical: f64| (logical * self.scale).round() as int32;
        // SAFETY: the menu is alive while `menu` holds a reference.
        unsafe { self.menu.popup(at(x), at(y)) };
    }
}

/// Ends the innermost open group as a submenu of the one around it.
fn close_group(open: &mut Vec<(String, Vec<MenuItem>)>) {
    if open.len() > 1
        && let Some((text, items)) = open.pop()
        && let Some((_, around)) = open.last_mut()
    {
        around.push(MenuItem::Submenu { text, items });
    }
}

/// Returns the host's item for `text` with `flags`, run by the editor's
/// target with `tag` when it has one. An entry that runs nothing has the tag
/// 0, which no item has, because JUCE's host runs the first entry whose tag
/// is the chosen one's.
fn entry(text: &str, flags: int32, tag: Option<int32>) -> (IContextMenuItem, bool) {
    let mut item = IContextMenuItem {
        name: [0; 128],
        tag: tag.unwrap_or(0),
        flags,
    };
    copy_utf16(text, &mut item.name);
    (item, tag.is_some())
}

/// Adds `items` to `added` as the host's items, each item with its tag, and
/// a submenu as a group.
fn flatten(items: &[MenuItem], added: &mut Vec<(IContextMenuItem, bool)>, tags: &mut Tags<String>) {
    for item in items {
        match item {
            MenuItem::Item {
                id,
                text,
                enabled,
                checked,
            } => {
                let tag = int32::try_from(tags.add(id.clone())).unwrap_or(int32::MAX);
                added.push(entry(text, item_flags(*enabled, *checked), Some(tag)));
            }
            MenuItem::Separator {} => added.push(entry("", kIsSeparator as int32, None)),
            MenuItem::Submenu { text, items } => {
                added.push(entry(text, kIsGroupStart as int32, None));
                flatten(items, added, tags);
                added.push(entry(text, kIsGroupEnd as int32, None));
            }
        }
    }
}

/// Returns an item's flags.
fn item_flags(enabled: bool, checked: bool) -> int32 {
    let mut flags = 0;
    if !enabled {
        flags |= kIsDisabled as int32;
    }
    if checked {
        flags |= kIsChecked as int32;
    }
    flags
}

/// What runs the editor's items that a user chooses in the host's menu.
struct Target {
    /// Each item's `id`, by its tag.
    tags: Tags<String>,
    chosen: RefCell<Chosen>,
}

impl Class for Target {
    type Interfaces = (IContextMenuTarget,);
}

impl IContextMenuTargetTrait for Target {
    unsafe fn executeMenuItem(&self, tag: int32) -> tresult {
        guard(kResultFalse, || {
            let id = usize::try_from(tag).ok().and_then(|tag| self.tags.id(tag));
            let Some(id) = id else {
                return kResultFalse;
            };
            // A choice that comes while an earlier one still runs is refused.
            match self.chosen.try_borrow_mut() {
                Ok(mut chosen) => {
                    chosen(id);
                    kResultOk
                }
                Err(_) => kResultFalse,
            }
        })
    }
}
