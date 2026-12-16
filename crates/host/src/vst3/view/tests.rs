//! The editor's view through its COM interfaces, with a stub editor that
//! records each call the exporter makes of it, and a host that calls back in
//! from inside the editor's own `open`, `close` and tick. Windows, Linux and
//! macOS only, because the exporter offers no view elsewhere.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::ffi::CStr;
use std::rc::Rc;

use ::vst3::Steinberg::Vst::IContextMenuItem_::Flags_::{
    kIsChecked, kIsDisabled, kIsGroupEnd, kIsGroupStart, kIsSeparator,
};
use ::vst3::Steinberg::Vst::IEditControllerTrait;
use ::vst3::Steinberg::{IPlugView, IPlugViewTrait, ViewRect, int32, kInternalError, kResultFalse};
use ::vst3::{ComPtr, ComRef};

use crate::faults::written;
use crate::layout::{AnyLayout, Width};
use crate::vst3::test_host::stub_window;
use crate::vst3::{ChildWindow, HiddenWindow, Refused, TestHost, TestView};
use crate::{
    AuCodes, Block, Category, Editor, EditorParts, HostMenus, MenuItem, ParentWindow, Parts,
    Plugin, PluginInfo, ProcessSetup, Processor, Size, Status,
};
use hapto_params::{Declarer, Kind, ParamDecl, ParamId, Params, host_id};

/// What the stub editor was asked to do, in order.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Call {
    Scale(f64),
    Size(u32, u32),
    Open,
    Close,
    Tick,
}

/// How the stub's `open` goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Opens {
    Fine,
    Fails,
    Panics,
}

thread_local! {
    static CALLS: RefCell<Vec<Call>> = const { RefCell::new(Vec::new()) };
    static OPENS: Cell<Opens> = const { Cell::new(Opens::Fine) };
    /// What the host does from inside the editor's `open`, as a message
    /// loop run there would deliver it.
    static DURING_OPEN: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    /// What the host does from inside the editor's `close`.
    static DURING_CLOSE: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    /// What the host does from inside the editor's tick.
    static DURING_TICK: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static EDITORS_DROPPED: Cell<u32> = const { Cell::new(0) };
    static PLUGINS_DROPPED: Cell<u32> = const { Cell::new(0) };
    /// Whether the next stub to drop panics as it does.
    static PANICS_AS_IT_DROPS: Cell<bool> = const { Cell::new(false) };
    /// Whether the next stub to close panics in its `close`.
    static PANICS_IN_CLOSE: Cell<bool> = const { Cell::new(false) };
    /// Whether the next stub to tick panics in its tick.
    static PANICS_IN_TICK: Cell<bool> = const { Cell::new(false) };
    /// The host's menus that the last stub to open was given.
    static MENUS: RefCell<Option<HostMenus>> = const { RefCell::new(None) };
    /// The parameter of the last plugin with one to make its editor.
    static GAIN: Cell<Option<ParamId>> = const { Cell::new(None) };
}

fn calls() -> Vec<Call> {
    CALLS.with(|calls| std::mem::take(&mut *calls.borrow_mut()))
}

fn record(call: Call) {
    CALLS.with(|calls| calls.borrow_mut().push(call));
}

/// Runs `during` from inside the next `open`.
fn during_open(during: impl FnOnce() + 'static) {
    DURING_OPEN.with(|slot| *slot.borrow_mut() = Some(Box::new(during)));
}

/// Runs `during` from inside the next `close`.
fn during_close(during: impl FnOnce() + 'static) {
    DURING_CLOSE.with(|slot| *slot.borrow_mut() = Some(Box::new(during)));
}

/// Runs `during` from inside the next tick.
fn during_tick(during: impl FnOnce() + 'static) {
    DURING_TICK.with(|slot| *slot.borrow_mut() = Some(Box::new(during)));
}

struct Stub;

impl Editor for Stub {
    fn size(&self) -> Size {
        Size {
            width: 320,
            height: 200,
        }
    }

    fn open(&mut self, parent: &ParentWindow) -> Result<(), Box<dyn Error>> {
        record(Call::Open);
        MENUS.with(|menus| *menus.borrow_mut() = parent.host_menus().cloned());
        if let Some(during) = DURING_OPEN.with(|slot| slot.borrow_mut().take()) {
            during();
        }
        match OPENS.with(Cell::get) {
            Opens::Fine => Ok(()),
            Opens::Fails => Err("no WebView runtime".into()),
            Opens::Panics => panic!("the editor's bug"),
        }
    }

    fn close(&mut self) {
        record(Call::Close);
        if let Some(during) = DURING_CLOSE.with(|slot| slot.borrow_mut().take()) {
            during();
        }
        if PANICS_IN_CLOSE.with(Cell::take) {
            panic!("the editor's bug in its close");
        }
    }

    fn set_size(&mut self, size: Size) {
        record(Call::Size(size.width, size.height));
    }

    fn set_scale(&mut self, scale: f64) {
        record(Call::Scale(scale));
    }

    fn tick(&mut self) {
        record(Call::Tick);
        if let Some(during) = DURING_TICK.with(|slot| slot.borrow_mut().take()) {
            during();
        }
        if PANICS_IN_TICK.with(Cell::take) {
            panic!("the editor's bug in its tick");
        }
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        EDITORS_DROPPED.with(|count| count.set(count.get() + 1));
        if PANICS_AS_IT_DROPS.with(Cell::take) {
            panic!("the editor's bug in its drop");
        }
    }
}

struct Through;

impl Processor for Through {
    type Layout = AnyLayout;

    fn process(&mut self, _block: Block<'_, AnyLayout>) -> Status {
        Status::Continue
    }
}

const fn info(name: &'static str) -> PluginInfo {
    PluginInfo {
        name,
        vendor: "Example",
        url: "",
        email: "",
        description: "",
        version: "0.1.0",
        id: "dev.example.view",
        vst3_class_id: [7; 16],
        au_codes: AuCodes {
            subtype: *b"view",
            manufacturer: *b"Exmp",
        },
        category: Category::Effect,
        features: &[],
        layouts: &[Width::STEREO],
        midi_input: false,
        midi_output: false,
        midi_groups: 1,
        note_controllers: &[],
        registered_controllers: &[],
    }
}

/// A plugin with the stub editor.
struct WithEditor;

impl Plugin for WithEditor {
    const INFO: PluginInfo = info("With editor");
    type Params = ();
    type Processor = Through;

    fn new(_params: (), _parts: Parts) -> Self {
        WithEditor
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }

    fn editor(&mut self, _parts: &EditorParts) -> Option<Box<dyn Editor>> {
        Some(Box::new(Stub))
    }
}

impl Drop for WithEditor {
    fn drop(&mut self) {
        PLUGINS_DROPPED.with(|count| count.set(count.get() + 1));
    }
}

/// A gain parameter.
#[derive(Clone)]
struct Gain;

impl Params for Gain {
    fn declare(p: &mut Declarer) -> Self {
        p.extend([ParamDecl::new(
            "gain",
            "Gain",
            Kind::continuous(0.0, 1.0, 0.0, None),
            0.5,
        )]);
        Gain
    }
}

/// A plugin with a gain and the stub editor.
struct WithGain;

impl Plugin for WithGain {
    const INFO: PluginInfo = info("With gain");
    type Params = Gain;
    type Processor = Through;

    fn new(_params: Gain, _parts: Parts) -> Self {
        WithGain
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }

    fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
        GAIN.with(|gain| gain.set(parts.ui().set().id("gain")));
        Some(Box::new(Stub))
    }
}

/// A plugin with no editor.
struct Bare;

impl Plugin for Bare {
    const INFO: PluginInfo = info("Bare");
    type Params = ();
    type Processor = Through;

    fn new(_params: (), _parts: Parts) -> Self {
        Bare
    }

    fn activate(&mut self, _setup: &ProcessSetup) -> Through {
        Through
    }
}

/// A host with a view of the stub, and the calls before the view's taken.
fn viewed() -> (TestHost<WithEditor>, TestView) {
    OPENS.with(|opens| opens.set(Opens::Fine));
    let host = TestHost::<WithEditor>::new();
    let view = host.view().expect("an editor");
    calls();
    (host, view)
}

fn item(id: &str, text: &str) -> MenuItem {
    MenuItem::Item {
        id: id.to_owned(),
        text: text.to_owned(),
        enabled: true,
        checked: false,
    }
}

/// A host with the gain's editor open in a view, the host's menus that the
/// editor was given, and the gain's id.
fn gain_menus() -> (TestHost<WithGain>, TestView, HostMenus, ParamId) {
    OPENS.with(|opens| opens.set(Opens::Fine));
    let host = TestHost::<WithGain>::new();
    let view = host.view().expect("an editor");
    assert_eq!(view.attach_raw(1), Ok(()));
    let menus = MENUS
        .with(|menus| menus.borrow().clone())
        .expect("the host offers menus");
    let gain = GAIN.with(Cell::get).expect("the gain's id");
    (host, view, menus, gain)
}

/// Returns the plugin's entries in the host's last menu, as each one's label
/// and flags.
fn added(host: &TestHost<WithGain>) -> Vec<(String, int32)> {
    host.host_menu().added
}

#[test]
fn the_host_s_menu_lists_its_own_items_with_a_group_as_a_submenu_and_runs_them() {
    let (host, _view, menus, gain) = gain_menus();
    let menu = menus.menu(gain).expect("the gain's menu");
    assert_eq!(host.host_menu().param, Some(host_id("gain")));
    let quick = MenuItem::Submenu {
        text: "Quick Controls".to_owned(),
        items: vec![item("host:3", "Assign to QC 1")],
    };
    assert_eq!(
        menu.items(),
        [
            item("host:0", "Edit Automation"),
            MenuItem::Separator,
            quick
        ]
    );
    assert!(menu.choose("host:3"));
    assert_eq!(host.host_items_ran(), [2], "the host's own target ran it");
}

#[test]
fn a_host_item_past_the_menu_s_end_or_one_that_can_t_be_chosen_runs_nothing() {
    let (host, _view, menus, gain) = gain_menus();
    let menu = menus.menu(gain).expect("the gain's menu");
    for id in ["host:99", "host:-1", "host:1", "host:2", "learn"] {
        assert!(!menu.choose(id), "{id}");
    }
    assert!(host.host_items_ran().is_empty());
}

#[test]
fn a_group_that_the_host_leaves_open_ends_with_the_menu() {
    let (host, _view, menus, gain) = gain_menus();
    host.offer_menu_items(&[
        ("Edit Automation", 0, 1),
        ("Quick Controls", kIsGroupStart as int32, 0),
        ("Assign to QC 1", 0, 2),
    ]);
    let menu = menus.menu(gain).expect("the gain's menu");
    let quick = MenuItem::Submenu {
        text: "Quick Controls".to_owned(),
        items: vec![item("host:2", "Assign to QC 1")],
    };
    assert_eq!(menu.items(), [item("host:0", "Edit Automation"), quick]);
}

#[test]
fn the_editor_s_items_go_after_the_host_s_with_their_flags() {
    let (host, _view, menus, gain) = gain_menus();
    let menu = menus.menu(gain).expect("the gain's menu");
    let learn = MenuItem::Item {
        id: "learn".to_owned(),
        text: "Learn MIDI controller".to_owned(),
        enabled: true,
        checked: true,
    };
    let forget = MenuItem::Item {
        id: "forget".to_owned(),
        text: "Forget MIDI controller".to_owned(),
        enabled: false,
        checked: false,
    };
    let more = MenuItem::Submenu {
        text: "More".to_owned(),
        items: vec![item("copy", "Copy value")],
    };
    menu.popup(10.0, 20.0, &[learn, forget, more], |_| {});
    assert_eq!(host.host_menu().popped, Some((10, 20)));
    let entries = [
        ("", kIsSeparator as int32),
        ("Learn MIDI controller", kIsChecked as int32),
        ("Forget MIDI controller", kIsDisabled as int32),
        ("More", kIsGroupStart as int32),
        ("Copy value", 0),
        ("More", kIsGroupEnd as int32),
    ]
    .map(|(text, flags)| (text.to_owned(), flags));
    assert_eq!(
        added(&host),
        entries,
        "a separator after the host's own, and the submenu as a group"
    );
}

/// macOS refuses a host's scale, so a view there keeps its points.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_host_s_menu_pops_up_at_the_view_s_scale() {
    let (host, view, menus, gain) = gain_menus();
    assert_eq!(view.set_scale(2.0), Ok(()));
    let menu = menus.menu(gain).expect("the gain's menu");
    menu.popup(
        10.0,
        20.0,
        &[item("learn", "Learn MIDI controller")],
        |_| {},
    );
    assert_eq!(host.host_menu().popped, Some((20, 40)));
}

#[test]
fn a_choice_of_the_editor_s_item_comes_back_by_its_id_and_runs_none_of_the_host_s() {
    let (host, _view, menus, gain) = gain_menus();
    let menu = menus.menu(gain).expect("the gain's menu");
    let chosen: Rc<RefCell<Vec<String>>> = Rc::default();
    let into = Rc::clone(&chosen);
    let more = MenuItem::Submenu {
        text: "More".to_owned(),
        items: vec![item("copy", "Copy value")],
    };
    let items = [item("learn", "Learn MIDI controller"), more];
    menu.popup(0.0, 0.0, &items, move |id| {
        into.borrow_mut().push(id.to_owned())
    });
    // Chosen as JUCE's host chooses, by the first entry of the item's tag,
    // which is never one of the host's own tags 1 and 2.
    assert!(host.choose_in_host_menu("Learn MIDI controller"));
    assert!(host.choose_in_host_menu("Copy value"));
    assert_eq!(*chosen.borrow(), ["learn", "copy"]);
    assert!(
        host.host_items_ran().is_empty(),
        "no item of the host's ran"
    );
}

#[test]
fn a_separator_goes_between_the_host_s_items_and_the_editor_s_only_when_both_have_some() {
    let (host, _view, menus, gain) = gain_menus();
    menus
        .menu(gain)
        .expect("the gain's menu")
        .popup(0.0, 0.0, &[], |_| {});
    assert!(added(&host).is_empty(), "no items of the editor's");
    host.offer_menu_items(&[]);
    let learn = item("learn", "Learn MIDI controller");
    menus
        .menu(gain)
        .expect("the gain's menu")
        .popup(0.0, 0.0, &[learn], |_| {});
    assert_eq!(
        added(&host),
        [("Learn MIDI controller".to_owned(), 0)],
        "no items of the host's"
    );
}

#[test]
fn once_the_view_goes_its_menus_make_none() {
    let (_host, view, menus, gain) = gain_menus();
    assert_eq!(view.remove(), Ok(()));
    drop(view);
    assert!(menus.menu(gain).is_none());
}

#[test]
fn a_plugin_with_no_editor_offers_no_view() {
    let host = TestHost::<Bare>::new();
    assert!(host.view().is_none());
}

#[test]
fn a_view_of_another_name_is_not_offered() {
    let (host, _view) = viewed();
    let (_, _, controller) = host.interfaces();
    for name in [c"settings".as_ptr(), std::ptr::null()] {
        // SAFETY: the component is alive while the host holds it; the name
        // is null or a terminated string.
        let view = unsafe { controller.createView(name) };
        assert!(view.is_null());
    }
}

/// The platform type of this system's windows, as a host names it.
#[cfg(windows)]
const PLATFORM: &CStr = c"HWND";
/// The platform type of this system's windows, as a host names it.
#[cfg(target_os = "linux")]
const PLATFORM: &CStr = c"X11EmbedWindowID";
/// The platform type of this system's windows, as a host names it.
#[cfg(target_os = "macos")]
const PLATFORM: &CStr = c"NSView";

#[test]
fn the_view_attaches_to_this_systems_window_only() {
    let (_host, view) = viewed();
    assert!(view.supports(PLATFORM));
    // A host that also offers a Wayland surface, as Studio One does, then
    // gives the view an X11 window.
    for other in [c"HWND", c"X11EmbedWindowID", c"WaylandSurfaceID", c"NSView"] {
        assert_eq!(view.supports(other), other == PLATFORM, "{other:?}");
    }
    assert!(view.can_resize());
    let view = view.interface();
    // SAFETY: the view is alive while `view` borrows it, and a null type is
    // what the call is checked with.
    let supported = unsafe { view.isPlatformTypeSupported(std::ptr::null()) };
    assert_eq!(supported, kResultFalse);
    let window = std::ptr::dangling_mut::<std::ffi::c_void>();
    // SAFETY: the view is alive, and the type is a terminated string valid
    // for the call. The window is a number, which the stub editor never
    // touches.
    let attached = unsafe { view.attached(window, c"WaylandSurfaceID".as_ptr()) };
    assert_eq!(attached, kResultFalse);
    assert!(calls().is_empty(), "the editor isn't told or opened");
}

#[test]
fn attaching_tells_the_editor_its_scale_and_size_then_opens_it() {
    let (_host, view) = viewed();
    assert_eq!(view.size(), Some((320, 200)));
    assert_eq!(view.attach_raw(1), Ok(()));
    assert_eq!(
        calls(),
        [Call::Scale(1.0), Call::Size(320, 200), Call::Open]
    );
    // Attached twice with no removal between: refused, the editor untouched.
    assert_eq!(view.attach_raw(1), Err(Refused(kResultFalse)));
    assert!(calls().is_empty());
    assert_eq!(view.remove(), Ok(()));
    assert_eq!(calls(), [Call::Close]);
}

#[test]
#[cfg_attr(miri, ignore = "it makes real windows, which the interpreter cannot")]
#[cfg_attr(
    target_os = "macos",
    ignore = "AppKit makes windows only on the main thread, and libtest runs each test on another"
)]
fn the_view_opens_in_a_child_window_a_host_places_in_its_own() {
    let (_host, view) = viewed();
    let window = HiddenWindow::new().expect("a window");
    let child = ChildWindow::new(&window, 0, 36, 320, 200).expect("a child");
    assert_eq!(view.attach(&child), Ok(()));
    assert_eq!(
        calls(),
        [Call::Scale(1.0), Call::Size(320, 200), Call::Open]
    );
    child.place(0, 36, 400, 260);
    assert_eq!(window.shown_children(), 1, "the child, in its place");
    assert_eq!(view.remove(), Ok(()));
    assert_eq!(calls(), [Call::Close]);
}

#[test]
fn a_null_window_is_refused_and_the_editor_not_opened() {
    let (_host, view) = viewed();
    assert!(view.attach_raw(0).is_err());
    assert!(calls().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_host_s_scale_is_refused_and_the_editor_keeps_its_points() {
    let (_host, view) = viewed();
    assert_eq!(view.set_scale(2.0), Err(Refused(kResultFalse)));
    assert_eq!(view.size(), Some((320, 200)));
    assert_eq!(view.attach_raw(1), Ok(()));
    assert_eq!(
        calls(),
        [Call::Scale(1.0), Call::Size(320, 200), Call::Open]
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_resize_reaches_the_editor_in_logical_pixels() {
    let (_host, view) = viewed();
    view.attach_raw(1).expect("opens");
    calls();
    view.resize(640, 480).expect("resizes");
    assert_eq!(calls(), [Call::Size(640, 480)]);
    assert_eq!(view.size(), Some((640, 480)));
    // At 150 %, the window's pixels are the screen's.
    view.set_scale(1.5).expect("scales");
    calls();
    view.resizes();
    view.resize(900, 600).expect("resizes");
    assert_eq!(calls(), [Call::Size(600, 400)]);
    assert_eq!(view.size(), Some((900, 600)));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_scale_before_opening_sizes_the_window_and_asks_for_nothing() {
    let (_host, view) = viewed();
    view.set_scale(2.0).expect("scales");
    assert!(view.resizes().is_empty());
    assert_eq!(view.size(), Some((640, 400)));
    view.attach_raw(1).expect("opens");
    assert_eq!(
        calls(),
        [Call::Scale(2.0), Call::Size(320, 200), Call::Open]
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_new_scale_while_open_asks_the_frame_for_the_editors_size_there() {
    let (_host, view) = viewed();
    view.attach_raw(1).expect("opens");
    calls();
    view.set_scale(1.25).expect("scales");
    // The frame passes the size straight back to `onSize`, as a host does;
    // it is the same logical size, so the editor hears only the scale.
    assert_eq!(view.resizes(), [(400, 250)]);
    assert_eq!(calls(), [Call::Scale(1.25)]);
    view.set_scale(1.25).expect("the same scale");
    assert!(view.resizes().is_empty());
    assert!(view.set_scale(0.0).is_err());
    assert!(view.set_scale(f32::NAN).is_err());
}

#[test]
fn a_view_attaches_again_after_it_was_removed() {
    let (_host, view) = viewed();
    view.attach_raw(1).expect("opens");
    view.remove().expect("removed");
    view.resize(400, 300).expect("resizes while closed");
    calls();
    view.attach_raw(2).expect("opens again");
    assert_eq!(calls(), [Call::Size(400, 300), Call::Open]);
    // A removal of a closed view closes nothing.
    view.remove().expect("removed");
    view.remove().expect("removed again");
    assert_eq!(calls(), [Call::Close]);
}

#[test]
fn a_tick_reaches_an_open_editor_and_not_a_closed_one() {
    let (host, view) = viewed();
    host.tick();
    assert!(calls().is_empty(), "not opened yet");
    view.attach_raw(1).expect("opens");
    calls();
    host.tick();
    host.tick();
    assert_eq!(calls(), [Call::Tick, Call::Tick]);
    view.remove().expect("removed");
    calls();
    host.tick();
    assert!(calls().is_empty(), "closed");
}

#[test]
fn two_views_each_have_an_editor_of_their_own() {
    let (host, first) = viewed();
    let second = host.view().expect("a second editor");
    first.attach_raw(1).expect("opens");
    second.attach_raw(2).expect("opens");
    calls();
    host.tick();
    assert_eq!(calls(), [Call::Tick, Call::Tick]);
    drop(second);
    assert_eq!(calls(), [Call::Close]);
    host.tick();
    assert_eq!(calls(), [Call::Tick]);
}

#[test]
fn an_editor_whose_tick_panics_is_closed_and_the_others_tick_on() {
    let (host, first) = viewed();
    let second = host.view().expect("a second editor");
    first.attach_raw(1).expect("opens");
    second.attach_raw(2).expect("opens");
    calls();
    PANICS_IN_TICK.with(|panics| panics.set(true));
    host.tick();
    host.expect_faults(1);
    // The first panicked and was closed; the second still ticked.
    assert_eq!(calls(), [Call::Tick, Call::Close, Call::Tick]);
    host.tick();
    assert_eq!(calls(), [Call::Tick], "the second alone");
    // Attached again by the host, the first opens and ticks again.
    first.remove().expect("removed");
    first.attach_raw(1).expect("opens again");
    assert_eq!(calls(), [Call::Open]);
    host.tick();
    assert_eq!(calls(), [Call::Tick, Call::Tick]);
}

#[test]
fn a_view_released_while_attached_closes_its_editor() {
    let (host, view) = viewed();
    view.attach_raw(1).expect("opens");
    calls();
    let dropped = EDITORS_DROPPED.with(Cell::get);
    drop(view);
    assert_eq!(calls(), [Call::Close]);
    assert_eq!(EDITORS_DROPPED.with(Cell::get), dropped + 1);
    host.tick();
    assert!(calls().is_empty());
}

#[test]
fn an_editor_that_panics_as_it_drops_is_a_fault_and_the_host_goes_on() {
    let (host, view) = viewed();
    view.attach_raw(1).expect("opens");
    calls();
    let dropped = EDITORS_DROPPED.with(Cell::get);
    PANICS_AS_IT_DROPS.with(|panics| panics.set(true));
    // The host's last reference: the editor closes and drops inside the
    // view's release, where a panic must not reach the host.
    drop(view);
    assert_eq!(calls(), [Call::Close]);
    assert_eq!(EDITORS_DROPPED.with(Cell::get), dropped + 1);
    host.expect_faults(1);
    host.tick();
}

#[test]
fn an_editor_that_panics_in_close_and_as_it_drops_is_two_faults_and_the_host_goes_on() {
    let (host, view) = viewed();
    view.attach_raw(1).expect("opens");
    calls();
    let dropped = EDITORS_DROPPED.with(Cell::get);
    PANICS_IN_CLOSE.with(|panics| panics.set(true));
    PANICS_AS_IT_DROPS.with(|panics| panics.set(true));
    // The panic in `close` is caught before the editor drops: were it still
    // unwinding, or the editor left for the view's own fields to drop, the
    // second panic would reach the host.
    drop(view);
    assert_eq!(calls(), [Call::Close]);
    assert_eq!(EDITORS_DROPPED.with(Cell::get), dropped + 1);
    host.expect_faults(2);
    host.tick();
}

#[test]
fn the_instance_released_before_its_view_lives_until_the_view_goes() {
    let (host, view) = viewed();
    view.attach_raw(1).expect("opens");
    calls();
    let plugins = PLUGINS_DROPPED.with(Cell::get);
    // The host terminates and releases the instance with the view still
    // attached, against the SDK's order.
    drop(host);
    assert_eq!(
        PLUGINS_DROPPED.with(Cell::get),
        plugins,
        "the view holds it"
    );
    assert_eq!(view.size(), Some((320, 200)));
    view.resize(400, 300).expect("still answers");
    // Released at last without a removal: the editor closes, then the
    // instance goes.
    drop(view);
    assert_eq!(calls(), [Call::Size(400, 300), Call::Close]);
    assert_eq!(PLUGINS_DROPPED.with(Cell::get), plugins + 1);
}

#[test]
fn a_view_call_from_another_thread_is_refused_and_counted() {
    let (host, view) = viewed();
    let interface = view.interface().clone();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            let mut rect = ViewRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // SAFETY: the view is alive while `view` holds it; `rect` is
            // valid for the call.
            let answer = unsafe { interface.getSize(&mut rect) };
            assert_eq!(answer, kInternalError);
            // SAFETY: as above.
            let answer = unsafe { interface.attached(stub_window(2), PLATFORM.as_ptr()) };
            assert_eq!(answer, kResultFalse);
        });
    });
    host.expect_faults(2);
    assert!(calls().is_empty());
    assert_eq!(view.size(), Some((320, 200)), "still answers here");
}

#[test]
fn an_editor_that_fails_to_open_is_a_fault_with_its_reason() {
    let (host, view) = viewed();
    OPENS.with(|opens| opens.set(Opens::Fails));
    written();
    assert_eq!(view.attach_raw(1), Err(Refused(kResultFalse)));
    host.expect_faults(1);
    let lines = written();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("editor failed to open"), "{}", lines[0]);
    assert!(
        lines[0].ends_with(
            ": no WebView runtime. Later faults of this kind in this instance are counted, \
             not reported."
        ),
        "{}",
        lines[0]
    );
    // Not open, so no tick and no close; a second failure writes no line.
    host.tick();
    view.remove().expect("removed");
    assert_eq!(
        calls(),
        [Call::Scale(1.0), Call::Size(320, 200), Call::Open]
    );
    assert!(view.attach_raw(1).is_err());
    host.expect_faults(1);
    assert!(written().is_empty());
    assert_eq!(calls(), [Call::Open], "told its size and scale already");
    // It opens once the editor can.
    OPENS.with(|opens| opens.set(Opens::Fine));
    assert_eq!(view.attach_raw(1), Ok(()));
}

#[test]
fn an_editor_that_panics_in_open_is_a_fault_and_stays_closed() {
    let (host, view) = viewed();
    OPENS.with(|opens| opens.set(Opens::Panics));
    assert_eq!(view.attach_raw(1), Err(Refused(kResultFalse)));
    host.expect_faults(1);
    calls();
    host.tick();
    view.remove().expect("removed");
    assert!(calls().is_empty(), "never opened");
    OPENS.with(|opens| opens.set(Opens::Fine));
    assert_eq!(view.attach_raw(1), Ok(()));
}

#[test]
fn a_resize_and_a_tick_from_inside_open_wait_until_it_returns() {
    let (host, view) = viewed();
    let interface = view.interface().clone();
    let host = std::rc::Rc::new(host);
    let ticker = std::rc::Rc::clone(&host);
    during_open(move || {
        ticker.tick(); // the timer, delivered by the toolkit's message loop
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 500,
            bottom: 400,
        };
        // SAFETY: the view is alive while `view` holds it; `rect` is valid
        // for the call.
        assert_eq!(unsafe { interface.onSize(&mut rect) }, 0);
    });
    assert_eq!(view.attach_raw(1), Ok(()));
    // The tick passed the editor over; the size is told once `open`
    // returned.
    assert_eq!(
        calls(),
        [
            Call::Scale(1.0),
            Call::Size(320, 200),
            Call::Open,
            Call::Size(500, 400)
        ]
    );
    host.tick();
    assert_eq!(calls(), [Call::Tick]);
}

#[test]
fn a_removal_from_inside_open_closes_the_editor_once_it_returns() {
    let (host, view) = viewed();
    let interface = view.interface().clone();
    during_open(move || {
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 500,
            bottom: 400,
        };
        // SAFETY: the view is alive while `view` holds it; `rect` is valid
        // for the calls.
        unsafe {
            assert_eq!(interface.onSize(&mut rect), 0);
            assert_eq!(interface.removed(), 0);
        }
    });
    assert_eq!(view.attach_raw(1), Ok(()));
    // Closed straight after `open`, with no size told to a closing editor.
    assert_eq!(
        calls(),
        [
            Call::Scale(1.0),
            Call::Size(320, 200),
            Call::Open,
            Call::Close
        ]
    );
    host.tick();
    assert!(calls().is_empty(), "closed");
    assert_eq!(view.attach_raw(1), Ok(()), "and opens again");
    assert_eq!(calls(), [Call::Size(500, 400), Call::Open]);
}

#[test]
fn an_attach_after_a_removal_inside_open_is_refused_and_counted() {
    let (host, view) = viewed();
    let interface = view.interface().clone();
    written();
    during_open(move || {
        // SAFETY: the view is alive while `view` holds it; the second window
        // is a stand-in that the stub never touches.
        unsafe {
            assert_eq!(interface.removed(), 0);
            let second = stub_window(2);
            assert_eq!(interface.attached(second, PLATFORM.as_ptr()), kResultFalse);
        }
    });
    assert_eq!(view.attach_raw(1), Ok(()));
    // The second window cannot be opened in while the first open runs, so
    // the host hears no and the developer reads why.
    host.expect_faults(1);
    let lines = written();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("editor failed to open"), "{}", lines[0]);
    assert!(lines[0].contains("attached the view again"), "{}", lines[0]);
    assert_eq!(
        calls(),
        [
            Call::Scale(1.0),
            Call::Size(320, 200),
            Call::Open,
            Call::Close
        ]
    );
    host.tick();
    assert!(calls().is_empty(), "closed, and the second window empty");
    assert_eq!(view.attach_raw(2), Ok(()), "until the editor opens again");
}

#[test]
fn an_attach_while_the_editor_closes_is_refused_and_counted() {
    let (host, view) = viewed();
    let interface = view.interface().clone();
    view.attach_raw(1).expect("opens");
    calls();
    written();
    during_close(move || {
        let second = stub_window(2);
        // SAFETY: the view is alive while `view` holds it; the second window
        // is a stand-in that the stub never touches.
        let answer = unsafe { interface.attached(second, PLATFORM.as_ptr()) };
        assert_eq!(answer, kResultFalse);
    });
    view.remove().expect("removed");
    host.expect_faults(1);
    assert_eq!(written().len(), 1);
    assert_eq!(calls(), [Call::Close]);
}

#[test]
fn an_attach_after_a_removal_inside_a_tick_is_refused_and_counted() {
    let (host, view) = viewed();
    let interface = view.interface().clone();
    view.attach_raw(1).expect("opens");
    calls();
    written();
    during_tick(move || {
        // SAFETY: the view is alive while `view` holds it; the second window
        // is a stand-in that the stub never touches.
        unsafe {
            assert_eq!(interface.removed(), 0);
            let second = stub_window(2);
            assert_eq!(interface.attached(second, PLATFORM.as_ptr()), kResultFalse);
        }
    });
    host.tick();
    // The removal waits for the tick to return, so the second window cannot
    // be opened in: the host hears no and the developer reads why.
    host.expect_faults(1);
    let lines = written();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("editor failed to open"), "{}", lines[0]);
    assert!(lines[0].contains("attached the view again"), "{}", lines[0]);
    assert_eq!(calls(), [Call::Tick, Call::Close]);
    host.tick();
    assert!(calls().is_empty(), "closed, and the second window empty");
    assert_eq!(view.attach_raw(2), Ok(()), "until the editor opens again");
}

/// The view is not freed under its own call, which Rust's aliasing rules
/// forbid and Miri refuses: what it holds goes after the call, and its own few
/// bytes leak.
#[test]
fn a_view_the_host_releases_from_inside_open_lets_its_editor_go_after_it() {
    let (_host, view) = viewed();
    // The host's only reference, as a raw pointer the host releases from
    // inside `open`.
    let raw = ComPtr::into_raw(view.interface().clone());
    drop(view);
    let dropped = EDITORS_DROPPED.with(Cell::get);
    during_open(move || {
        // SAFETY: `raw` owns one reference, released here.
        drop(unsafe { ComPtr::<IPlugView>::from_raw(raw) });
        assert_eq!(EDITORS_DROPPED.with(Cell::get), dropped, "still held");
    });
    // SAFETY: `raw` is alive until the release inside `open`; the call holds
    // the view itself from then on.
    let answer = unsafe {
        ComRef::from_raw(raw)
            .expect("a view")
            .attached(stub_window(2), PLATFORM.as_ptr())
    };
    assert_eq!(answer, 0);
    // Released once the call returned: the editor closed and went.
    assert_eq!(
        calls(),
        [
            Call::Scale(1.0),
            Call::Size(320, 200),
            Call::Open,
            Call::Close
        ]
    );
    assert_eq!(EDITORS_DROPPED.with(Cell::get), dropped + 1);
}
