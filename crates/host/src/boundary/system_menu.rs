//! The system's own context menu over an editor's window, which an editor
//! pops up for a parameter where the host offers no menu. Windows has Win32's
//! menu and macOS has AppKit's. On Linux an editor's own toolkit draws its
//! menus.

use crate::menu::ContextMenu;
#[cfg(all(hapto_editor, any(windows, target_os = "macos")))]
use crate::{
    MenuItem,
    menu::{Chosen, Menu},
};

/// The system's context menu over the host's window, which an editor takes
/// from its [`ParentWindow`](crate::ParentWindow) as it opens and keeps while
/// it is open.
///
/// # Examples
///
/// ```
/// use hapto_host::{MenuItem, ParentWindow};
///
/// /// Pops the system's menu up over the editor at the host's `scale`, with a
/// /// Reset. `chosen` is called with the id of the item that the user
/// /// chooses. On Linux, which has no such menu, nothing pops up.
/// fn reset_menu(parent: &ParentWindow, scale: f64, chosen: impl FnMut(&str) + 'static) {
///     let Some(menu) = parent.system_menu() else {
///         return;
///     };
///     let items = [MenuItem::Item {
///         id: "reset".to_owned(),
///         text: "Reset".to_owned(),
///         enabled: true,
///         checked: false,
///     }];
///     menu.menu(scale).popup(10.0, 20.0, &items, chosen);
/// }
/// ```
#[derive(Debug, Clone)]
pub struct SystemMenu {
    window: platform::Window,
}

impl SystemMenu {
    /// Returns the menu over the window that `raw` names, or `None` on a
    /// system whose editors draw their own menus.
    pub(crate) fn over(raw: raw_window_handle::RawWindowHandle) -> Option<Self> {
        platform::Window::of(raw).map(|window| SystemMenu { window })
    }

    /// Returns the menu as a parameter's context menu, which has no items of
    /// its own, for a host whose `scale` turns logical pixels into the
    /// window's. It pops up modally, so it returns once it closes, and runs a
    /// message loop of its own while it is up.
    pub fn menu(&self, scale: f64) -> ContextMenu {
        self.window.menu(scale)
    }
}

/// The system's menu over a window, at a host's scale.
#[cfg(all(hapto_editor, any(windows, target_os = "macos")))]
struct Popup {
    window: platform::Window,
    scale: f64,
}

#[cfg(all(hapto_editor, any(windows, target_os = "macos")))]
impl Menu for Popup {
    fn items(&self) -> Vec<MenuItem> {
        Vec::new()
    }

    fn choose(&self, _id: &str) -> bool {
        false
    }

    fn popup(self: Box<Self>, x: f64, y: f64, items: &[MenuItem], mut chosen: Chosen) {
        if let Some(id) = self.window.popup(x, y, self.scale, items) {
            chosen(&id);
        }
    }
}

#[cfg(all(hapto_editor, windows))]
mod platform {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::Foundation::{HWND, POINT};
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MENU_ITEM_FLAGS, MF_CHECKED, MF_GRAYED,
        MF_POPUP, MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
        TrackPopupMenuEx,
    };

    use super::Popup;
    use crate::MenuItem;
    use crate::menu::{ContextMenu, Tags};

    /// The host's window, which owns the menu.
    #[derive(Debug, Clone)]
    pub(super) struct Window(HWND);

    impl Window {
        pub(super) fn of(raw: RawWindowHandle) -> Option<Self> {
            match raw {
                RawWindowHandle::Win32(window) => Some(Window(window.hwnd.get() as HWND)),
                _ => None,
            }
        }

        /// Returns the menu over the window, at a host's `scale`.
        pub(super) fn menu(&self, scale: f64) -> ContextMenu {
            ContextMenu::new(Popup {
                window: self.clone(),
                scale,
            })
        }

        /// Shows a Win32 popup menu owned by the window, and returns the `id`
        /// of the item that the user chose. A window that the host has
        /// destroyed shows nothing, because Win32 checks the handle, and so
        /// does a menu that Win32 couldn't make whole.
        pub(super) fn popup(
            &self,
            x: f64,
            y: f64,
            scale: f64,
            items: &[MenuItem],
        ) -> Option<String> {
            // SAFETY: it makes a new menu, which `DestroyMenu` frees below.
            let menu = unsafe { CreatePopupMenu() };
            if menu.is_null() {
                return None;
            }
            let mut tags = Tags::default();
            let made = append(menu, items, &mut tags);
            let command = made.map(|()| self.track(menu, x * scale, y * scale));
            // SAFETY: `menu` is the menu made above, and its submenus go with
            // it.
            unsafe { DestroyMenu(menu) };
            let id = tags.id(usize::try_from(command?).ok()?)?;
            Some((*id).to_owned())
        }

        /// Shows `menu` at `x`, `y`, in the window's pixels, and returns the
        /// chosen item's command, or 0 for none, once the menu closes.
        fn track(&self, menu: HMENU, x: f64, y: f64) -> i32 {
            let mut point = POINT {
                x: x.round() as i32,
                y: y.round() as i32,
            };
            // SAFETY: Win32 checks the window's handle, and `point` is valid
            // for the call.
            unsafe { ClientToScreen(self.0, &mut point) };
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY;
            // SAFETY: as above, and `menu` is a live menu.
            unsafe { TrackPopupMenuEx(menu, flags, point.x, point.y, self.0, std::ptr::null()) }
        }
    }

    /// Appends `items` to `menu`, each item with its tag as its command.
    /// Returns `None` when Win32 couldn't make a submenu.
    fn append<'a>(menu: HMENU, items: &'a [MenuItem], tags: &mut Tags<&'a str>) -> Option<()> {
        for item in items {
            match item {
                MenuItem::Item {
                    id,
                    text,
                    enabled,
                    checked,
                } => {
                    let command = tags.add(id);
                    let text = wide(&label(text));
                    // SAFETY: `menu` is a live menu, and `text` a
                    // NUL-terminated string that it copies.
                    unsafe { AppendMenuW(menu, flags(*enabled, *checked), command, text.as_ptr()) };
                }
                MenuItem::Separator => {
                    // SAFETY: `menu` is a live menu, and a separator has no
                    // text.
                    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) };
                }
                MenuItem::Submenu { text, items } => {
                    // SAFETY: it makes a new menu, which `menu` owns once it
                    // is appended.
                    let submenu = unsafe { CreatePopupMenu() };
                    if submenu.is_null() {
                        return None;
                    }
                    let text = wide(&label(text));
                    // SAFETY: as for an item, and `submenu` is a live menu,
                    // which `menu` destroys with itself from now on.
                    unsafe {
                        AppendMenuW(menu, MF_POPUP | MF_STRING, submenu as usize, text.as_ptr())
                    };
                    append(submenu, items, tags)?;
                }
            }
        }
        Some(())
    }

    /// Returns an item's flags.
    pub(super) fn flags(enabled: bool, checked: bool) -> MENU_ITEM_FLAGS {
        let mut flags = MF_STRING;
        if !enabled {
            flags |= MF_GRAYED;
        }
        if checked {
            flags |= MF_CHECKED;
        }
        flags
    }

    /// Returns `text` as Win32 shows it, with each `&` doubled, because
    /// Win32 reads a single `&` as the mark of the next letter's shortcut.
    pub(super) fn label(text: &str) -> String {
        text.replace('&', "&&")
    }

    /// Returns `text` as a NUL-terminated UTF-16 string.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }
}

#[cfg(all(hapto_editor, target_os = "macos"))]
mod platform {
    use std::cell::{Cell, OnceCell};

    use objc2::rc::{Retained, Weak};
    use objc2::runtime::{AnyObject, NSObject, Sel};
    use objc2::{ClassType, MainThreadMarker, MainThreadOnly, msg_send, sel};
    use objc2_app_kit::{NSControlStateValueOn, NSMenu, NSMenuItem, NSView};
    use objc2_foundation::{NSPoint, NSString};
    use raw_window_handle::RawWindowHandle;

    use super::Popup;
    use crate::MenuItem;
    use crate::boundary::{class, module_token};
    use crate::menu::{ContextMenu, Tags};

    thread_local! {
        /// The tag of the item that the user chose in the menu that is up.
        static CHOSEN: Cell<Option<isize>> = const { Cell::new(None) };
        /// The object whose method each item calls, made at the first menu.
        static TARGET: OnceCell<Option<Retained<AnyObject>>> = const { OnceCell::new() };
    }

    /// The host's view, which the menu pops up over. It is weak, because an
    /// Audio Units view owns the editor that keeps the menu.
    #[derive(Debug, Clone)]
    pub(super) struct Window(Weak<NSView>);

    impl Window {
        pub(super) fn of(raw: RawWindowHandle) -> Option<Self> {
            let RawWindowHandle::AppKit(view) = raw else {
                return None;
            };
            // SAFETY: an exporter makes an AppKit handle only from the live
            // `NSView` that a host or an app hands it.
            let view = unsafe { Retained::retain(view.ns_view.as_ptr().cast::<NSView>()) }?;
            Some(Window(Weak::from_retained(&view)))
        }

        /// Returns the menu over the view, at a host's `scale`.
        pub(super) fn menu(&self, scale: f64) -> ContextMenu {
            ContextMenu::new(Popup {
                window: self.clone(),
                scale,
            })
        }

        /// Shows an AppKit menu over the view, and returns the `id` of the
        /// item that the user chose. A view that has gone shows nothing.
        /// AppKit's points are logical pixels already, so it doesn't read
        /// `scale`.
        pub(super) fn popup(
            &self,
            x: f64,
            y: f64,
            _scale: f64,
            items: &[MenuItem],
        ) -> Option<String> {
            let mtm = MainThreadMarker::new()?;
            let view = self.0.load()?;
            TARGET.with(|target| {
                let target = target.get_or_init(make_target).as_deref()?;
                let mut tags = Tags::default();
                let menu = make_menu(mtm, items, target, &mut tags);
                // A view that isn't flipped counts its points up from its
                // bottom edge.
                let y = if view.isFlipped() {
                    y
                } else {
                    view.bounds().size.height - y
                };
                CHOSEN.set(None);
                menu.popUpMenuPositioningItem_atLocation_inView(
                    None,
                    NSPoint::new(x, y),
                    Some(&view),
                );
                let id = tags.id(usize::try_from(CHOSEN.take()?).ok()?)?;
                Some((*id).to_owned())
            })
        }
    }

    /// Returns a menu of `items` whose items call `target`, each item with
    /// its tag.
    fn make_menu<'a>(
        mtm: MainThreadMarker,
        items: &'a [MenuItem],
        target: &AnyObject,
        tags: &mut Tags<&'a str>,
    ) -> Retained<NSMenu> {
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let none = NSString::from_str("");
        for item in items {
            let entry = match item {
                MenuItem::Item {
                    id,
                    text,
                    enabled,
                    checked,
                } => {
                    // SAFETY: the selector names the target's method, which
                    // takes the item that calls it.
                    let entry = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(text),
                            Some(sel!(choose:)),
                            &none,
                        )
                    };
                    // SAFETY: the target is an object of the class that has
                    // the method, which the thread keeps for good.
                    unsafe { entry.setTarget(Some(target)) };
                    entry.setTag(isize::try_from(tags.add(id)).unwrap_or(isize::MAX));
                    entry.setEnabled(*enabled);
                    if *checked {
                        entry.setState(NSControlStateValueOn);
                    }
                    entry
                }
                MenuItem::Separator => NSMenuItem::separatorItem(mtm),
                MenuItem::Submenu { text, items } => {
                    // SAFETY: an item with no action, which opens its
                    // submenu.
                    let entry = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            NSMenuItem::alloc(mtm),
                            &NSString::from_str(text),
                            None,
                            &none,
                        )
                    };
                    entry.setSubmenu(Some(&make_menu(mtm, items, target, tags)));
                    entry
                }
            };
            menu.addItem(&entry);
        }
        menu
    }

    /// Returns an object of the menu's target class, whose `choose:` method
    /// keeps the tag of the item that calls it.
    fn make_target() -> Option<Retained<AnyObject>> {
        let class = class(
            "MenuTarget",
            module_token(),
            NSObject::class(),
            |mut builder| {
                // SAFETY: the function has the prototype of an action that
                // takes its sender.
                unsafe {
                    builder.add_method(
                        sel!(choose:),
                        choose as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut NSMenuItem),
                    );
                }
                builder.register()
            },
        )?;
        // SAFETY: `new` makes an object of a class with no fields of its own.
        unsafe { msg_send![class, new] }
    }

    /// Keeps the tag of the item that the user chose.
    ///
    /// # Safety
    ///
    /// AppKit's contract for an action: `item` is null or the live item that
    /// calls it.
    unsafe extern "C-unwind" fn choose(_this: *mut AnyObject, _cmd: Sel, item: *mut NSMenuItem) {
        // SAFETY: the caller's.
        if let Some(item) = unsafe { item.as_ref() } {
            CHOSEN.set(Some(item.tag()));
        }
    }
}

#[cfg(not(all(hapto_editor, any(windows, target_os = "macos"))))]
mod platform {
    use raw_window_handle::RawWindowHandle;

    use crate::menu::ContextMenu;

    /// No window, because an editor's own toolkit draws its menus here.
    #[derive(Debug, Clone)]
    pub(super) enum Window {}

    impl Window {
        pub(super) fn of(_raw: RawWindowHandle) -> Option<Self> {
            None
        }

        pub(super) fn menu(&self, _scale: f64) -> ContextMenu {
            match *self {}
        }
    }
}

#[cfg(all(test, windows, feature = "vst3", feature = "test-host"))]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        KillTimer, MF_CHECKED, MF_GRAYED, MF_STRING, PostMessageW, SetTimer, WM_KEYDOWN,
    };

    use super::platform::{flags, label};
    use crate::vst3::HiddenWindow;
    use crate::{MenuItem, ParentWindow};

    /// The virtual keys that move through a menu.
    const DOWN: u16 = 0x28;
    const RIGHT: u16 = 0x27;
    const RETURN: u16 = 0x0d;
    const ESCAPE: u16 = 0x1b;

    thread_local! {
        /// The keys that the menu gets once it is up, and the window that
        /// owns it.
        static KEYS: Cell<(&'static [u16], HWND)> = const { Cell::new((&[], std::ptr::null_mut())) };
    }

    /// Posts the test's keys once, which the menu's own message loop reads.
    unsafe extern "system" fn press(_: HWND, _: u32, timer: usize, _: u32) {
        let (keys, owner) = KEYS.get();
        // SAFETY: the thread's own timer, which this callback runs for.
        unsafe { KillTimer(std::ptr::null_mut(), timer) };
        for key in keys {
            // SAFETY: Win32 checks the window's handle.
            unsafe { PostMessageW(owner, WM_KEYDOWN, usize::from(*key), 0) };
        }
    }

    fn item(id: &str) -> MenuItem {
        MenuItem::Item {
            id: id.to_owned(),
            text: id.to_owned(),
            enabled: true,
            checked: false,
        }
    }

    /// Pops a menu with a submenu up over a hidden window, presses `keys` in
    /// it, and returns the ids that it chose.
    ///
    /// The menu takes the focus from the app in front, and it stays up until
    /// someone clicks when the posted keys don't reach it. So the tests that
    /// call this are ignored in a normal run, and `docs/testing.md` says how
    /// to run them.
    fn press_in_menu(keys: &'static [u16]) -> Vec<String> {
        let window = HiddenWindow::new().expect("a window");
        let raw = window.window_handle().expect("a handle").as_raw();
        let RawWindowHandle::Win32(win32) = raw else {
            panic!("a Win32 window");
        };
        KEYS.set((keys, win32.hwnd.get() as HWND));
        let menu = ParentWindow::new(raw)
            .system_menu()
            .expect("Windows has one")
            .menu(1.5);
        assert!(menu.items().is_empty(), "no items of its own");
        // SAFETY: a timer of the thread's own, which the menu's message loop
        // fires, with a callback of the prototype that it calls.
        unsafe { SetTimer(std::ptr::null_mut(), 0, 10, Some(press)) };
        let more = MenuItem::Submenu {
            text: "more".to_owned(),
            items: vec![item("b"), item("c")],
        };
        let chosen = Rc::new(RefCell::new(Vec::new()));
        let into = Rc::clone(&chosen);
        menu.popup(
            10.0,
            10.0,
            &[item("a"), MenuItem::Separator, more, item("d")],
            move |id| into.borrow_mut().push(id.to_owned()),
        );
        chosen.take()
    }

    #[test]
    #[ignore = "pops up a real menu, which takes the focus from the app in front, so it runs only with --ignored"]
    fn the_system_menu_returns_the_id_of_the_item_chosen_in_a_submenu() {
        assert_eq!(press_in_menu(&[DOWN, DOWN, RIGHT, DOWN, RETURN]), ["c"]);
    }

    #[test]
    #[ignore = "pops up a real menu, which takes the focus from the app in front, so it runs only with --ignored"]
    fn an_item_after_a_submenu_is_numbered_past_the_submenu_s_items() {
        assert_eq!(press_in_menu(&[DOWN, DOWN, DOWN, RETURN]), ["d"]);
    }

    #[test]
    fn an_item_s_flags_gray_it_and_check_it_and_its_label_keeps_each_ampersand() {
        assert_eq!(flags(true, false), MF_STRING);
        assert_eq!(flags(false, true), MF_STRING | MF_GRAYED | MF_CHECKED);
        assert_eq!(label("R&D & more"), "R&&D && more");
    }

    #[test]
    #[ignore = "pops up a real menu, which takes the focus from the app in front, so it runs only with --ignored"]
    fn a_system_menu_closed_without_a_choice_chooses_nothing() {
        assert_eq!(press_in_menu(&[ESCAPE]), Vec::<String>::new());
    }
}
