//! A plugin's page in the host's window: a WebView, through wry, that loads
//! the page built into the plugin and joins it to the protocol's native
//! side.
//!
//! A plugin describes its page with [`Page`]: the files built into it, its
//! size, and the values the page shows and writes. The page calls the
//! plugin's own methods that [`hapto_host::commands`] marks.
//! [`include_page!`](crate::include_page!) includes the files that the plugin's
//! build script lists, and [`page!`](crate::page!) makes the plugin's page of
//! them and the [`EditorParts`] that `Plugin::editor` takes.
//! [`Page::into_editor`] gives the [`Editor`] that
//! [`Plugin::editor`](hapto_host::Plugin::editor) hands out, and the exporter
//! does the rest: it opens the editor in the host's window, sizes it, ticks it
//! after the plugin's idle, and closes it.
//!
//! What the editor does:
//!
//! - **The page's files** are served from the bytes built into the plugin,
//!   over a scheme of the editor's own, with their content types; any other
//!   path is answered 404. A debug build loads a dev server instead when
//!   `HAPTO_PAGE_DEV_URL` is set, so the page's hot reload works in the
//!   plugin's window, with or without the files built in. A release build
//!   never reads it.
//! - **Messages.** What the page posts goes to a
//!   [`Dispatcher`](hapto_bridge::Dispatcher) over the plugin's parameters, as
//!   it arrives; what the dispatcher posts reaches the page in order. The
//!   page's side is `webviewTransport` in the `@hapto/page` package. Each tick
//!   tells the page what changed. A call of one of the plugin's commands waits
//!   in the editor's parts ([`EditorParts::call`]) for the plugin's tick. The
//!   editor's tick after the command's result answers the page, after the
//!   messages of the call's channels that came before it.
//! - **Only the page.** The WebView navigates nowhere but the page, opens no
//!   new window, takes no message from any other document, and takes a file
//!   dropped on it from outside to nothing, where WebView2 would open it in
//!   the page's place.
//!   On Windows that also turns off HTML drag and drop inside the page.
//! - **The keyboard.** The WebView takes it when the page is clicked, not as
//!   it opens. Whenever nothing in the page needs keys, after a click, a drag
//!   or a field's blur, the page's `webviewTransport` asks, and the editor
//!   gives the keyboard back to the host's window, so a key such as the space
//!   bar reaches the host again. A field, a `select` and a control marked
//!   `data-hapto-keys` keep it while they have the focus. On Linux, X sends a
//!   key to the window under the pointer, so even while the page holds the
//!   keyboard, a key pressed with the pointer outside the page reaches the
//!   host. The ask is not a protocol message, and the dispatcher never sees
//!   it.
//! - **Its data folder** is the engine's own folder inside the plugin's data
//!   folder, which is named by the plugin's
//!   [`id`](hapto_host::PluginInfo::id). The editor sets it, because a host
//!   below `Program Files` can't write WebView2's default folder, beside the
//!   host's executable. Every instance of the plugin shares it. On macOS the
//!   folder's path names a WebKit data store instead, which WebKit keeps inside
//!   the app that shows the page, so each host has its own copy of the page's
//!   storage.
//! - **Faults.** A WebView that does not start fails `open`, which is a fault
//!   of the instance with the WebView's reason, and the host and the audio go
//!   on. On Windows the WebView starts in a window of Hapto's own and moves
//!   into the host's once it has started, so a failed one leaves nothing there.
//!   The first time a page answers its `ready` after an open, one line says
//!   how long it took, where the fault lines go, and one line says when an
//!   open page is gone, as when its helper process on Linux exits.
//!
//! The editor exists on Windows, with WebView2, on macOS, with WKWebView in an
//! AppKit view, and on Linux, with WebKitGTK in an X11 window. The WebView2 and
//! WKWebView views live in the host's process. On Linux WebKitGTK runs in a
//! helper process, one for each plugin in each host process, so the host's
//! process loads no GTK. This crate builds the helper, `hapto-webview-helper`,
//! with its `helper` feature, and the editor runs it from the folder that holds
//! the plugin's module, where `cargo hapto build` and `cargo hapto dev` put it.
//! Elsewhere [`Page::into_editor`] gives `None`, and the host shows its own
//! controls. This crate is a shell: `hapto-bridge` and the core crates have no
//! window or WebView dependency.
//!
//! # Examples
//!
//! A plugin's editor: its built page, a size and the values that it shows,
//! and a command that the page calls.
//!
//! ```
//! use hapto_host::{Commands, Editor, EditorParts, Plugin, Size, ValueFields, Values};
//! use hapto_params::Value;
//! # use hapto_host::layout::Stereo;
//! # use hapto_host::{AuCodes, Block, Category, Parts, PluginInfo, ProcessSetup, Processor, Status};
//! # struct Through;
//! # impl Processor for Through {
//! #     type Layout = Stereo;
//! #     fn process(&mut self, _block: Block<'_, Stereo>) -> Status { Status::Continue }
//! # }
//!
//! /// The values that the page shows and writes.
//! #[derive(ValueFields)]
//! struct PanelValues {
//!     /// The document's title.
//!     title: Value<String>,
//! }
//!
//! struct Panel {
//!     values: PanelValues,
//! }
//!
//! #[hapto_host::commands]
//! impl Panel {
//!     /// The plugin's version, for the page's footer.
//!     pub fn version(&self) -> &'static str {
//!         Self::INFO.version
//!     }
//! }
//!
//! impl Plugin for Panel {
//! #   const INFO: PluginInfo = PluginInfo {
//! #       name: "Panel",
//! #       vendor: "Example",
//! #       url: "",
//! #       email: "",
//! #       description: "",
//! #       version: "0.1.0",
//! #       id: "dev.example.panel",
//! #       vst3_class_id: [0; 16],
//! #       au_codes: AuCodes { subtype: *b"panl", manufacturer: *b"Exmp" },
//! #       category: Category::Effect,
//! #       features: &[],
//! #       layouts: &[],
//! #       midi_input: false,
//! #       midi_output: false,
//! #       midi_groups: 1,
//! #       note_controllers: &[],
//! #       registered_controllers: &[],
//! #   };
//!     const COMMANDS: Commands<Self> = Commands::methods();
//!     const VALUES: Values = Values::fields::<PanelValues>();
//!     type Params = ();
//!     type Processor = Through;
//!
//!     fn new(_params: (), parts: Parts) -> Self {
//!         let title = Value::new(String::from("Untitled"), parts.set());
//!         Panel {
//!             values: PanelValues { title },
//!         }
//!     }
//!
//!     fn activate(&mut self, _setup: &ProcessSetup) -> Through {
//!         Through
//!     }
//!
//!     fn editor(&mut self, parts: &EditorParts) -> Option<Box<dyn Editor>> {
//!         hapto_webview::page!(parts)
//!             .with_size(Size { width: 480, height: 320 })
//!             .values(&self.values)
//!             .into_editor()
//!     }
//! }
//!
//! let (params, parts) = Parts::for_plugin::<Panel>()?;
//! let editor_parts = EditorParts::of(&parts);
//! let mut panel = Panel::new(params, parts);
//! // An editor on Windows, Linux and macOS, none elsewhere.
//! assert_eq!(
//!     panel.editor(&editor_parts).is_some(),
//!     cfg!(any(windows, target_os = "linux", target_os = "macos"))
//! );
//! # Ok::<(), hapto_params::DeclError>(())
//! ```

#[cfg_attr(
    not(any(test, hapto_wry)),
    expect(dead_code, reason = "only the code that runs wry serves the page")
)]
mod assets;
#[cfg(hapto_webview)]
mod editor;
#[cfg(test)]
mod fixtures;
#[cfg(any(hapto_webview, test))]
mod menus;
#[cfg(any(hapto_webview, test))]
mod native;
#[cfg(hapto_webview)]
mod panel;
#[cfg(hapto_webview)]
mod platform;
#[cfg(any(test, hapto_helper, hapto_webkitgtk))]
mod wire;
#[cfg(hapto_wry)]
mod wry_page;

#[cfg(hapto_helper)]
#[doc(hidden)]
pub mod helper;
#[cfg(hapto_webview)]
#[doc(hidden)]
pub use panel::Panel;
#[cfg(hapto_webkitgtk)]
#[doc(hidden)]
pub use platform::set_helper;
/// The page's helper program's name, for a test that checks it against the
/// program that Cargo builds.
#[cfg(hapto_webkitgtk)]
#[doc(hidden)]
pub const HELPER: &str = wire::HELPER;

use hapto_bridge::BoundValues;
use hapto_host::__private::BindValue;
use hapto_host::{Editor, EditorParts, Size, ValueFields};
use hapto_params::{LiveValue, Value};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use assets::Asset;

/// A plugin's page: the files built into it, its size and the values it
/// shows and writes, from which [`into_editor`](Self::into_editor) makes the
/// editor. The page calls the plugin's commands through the editor's parts.
///
/// The [crate overview](crate) shows a plugin that hands one out.
///
/// # Examples
///
/// ```
/// use hapto_host::{Editor, EditorParts, Size, ValueFields};
/// use hapto_params::Value;
/// use hapto_webview::{Asset, Page};
///
/// const PAGE: &[Asset] = &[Asset { path: "index.html", bytes: b"<!doctype html>" }];
///
/// /// The values that the plugin names in its `Plugin::VALUES`.
/// #[derive(ValueFields)]
/// struct DocumentValues {
///     /// The document's name.
///     name: Value<String>,
/// }
///
/// /// The editor of a plugin that keeps its document's name for its page.
/// fn editor(parts: &EditorParts, values: &DocumentValues) -> Option<Box<dyn Editor>> {
///     Page::new(parts, PAGE)
///         .with_size(Size { width: 480, height: 320 })
///         .values(values)
///         .into_editor()
/// }
/// ```
#[cfg_attr(
    not(hapto_webview),
    expect(dead_code, reason = "only the editor reads the page's files")
)]
pub struct Page {
    name: &'static str,
    id: &'static str,
    /// What the page writes the parameters and calls the commands through.
    parts: EditorParts,
    assets: &'static [Asset],
    size: Size,
    /// The values that [`values`](Self::values) bound, or none before it
    /// runs.
    values: Option<BoundValues>,
    /// Whether WebKitGTK may draw the page with the GPU.
    accelerated: bool,
    /// The plugin's own labels of Learn and Forget in each parameter's menu,
    /// or `None` for Hapto's.
    texts: Option<LearnTexts>,
}

/// The labels of Learn and Forget in a parameter's menu.
#[cfg_attr(
    not(any(hapto_webview, test)),
    expect(dead_code, reason = "only the editor's menus read them")
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LearnTexts {
    pub(crate) learn: String,
    pub(crate) forget: String,
}

impl Page {
    /// The size a page opens at unless [`with_size`](Self::with_size) gives
    /// one.
    pub const SIZE: Size = Size {
        width: 640,
        height: 400,
    };

    /// Makes the plugin's page from its editor's parts and `assets`, its
    /// built files. The page writes the parameters through a clone of the
    /// parts' handle ([`EditorParts::ui`]), so a drag on the page is a
    /// user's, and calls the plugin's commands through them
    /// ([`EditorParts::call`]). With no files, only a debug build's dev
    /// server shows it.
    /// [`page!`] makes one from the files that the crate's build script
    /// embeds.
    ///
    /// Thread: main. [`Page`] shows one.
    pub fn new(parts: &EditorParts, assets: &'static [Asset]) -> Self {
        let info = parts.info();
        Page {
            name: info.name,
            id: info.id,
            parts: parts.clone(),
            assets,
            size: Self::SIZE,
            values: None,
            accelerated: false,
            texts: None,
        }
    }

    /// Sets the size it opens at, in logical pixels. The host may resize it
    /// from there.
    pub fn with_size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// Lets WebKitGTK draw the page with the GPU on Linux.
    ///
    /// Without this call, WebKitGTK draws the page in software, because its
    /// GPU path shows a blank page on some systems, such as virtual machines
    /// and some with NVIDIA's drivers. Call it for a page that needs the GPU,
    /// such as one that uses WebGL, and test the page on the systems that its
    /// users run. The first of the plugin's pages to open in a host's process
    /// sets it for all of them there, because one helper process shows them
    /// all. WebView2 on Windows always draws with the GPU.
    pub fn with_hardware_acceleration(mut self) -> Self {
        self.accelerated = true;
        self
    }

    /// Sets the labels of Learn and Forget, the items that Hapto adds to
    /// each parameter's menu, as for a plugin in another language.
    ///
    /// Without this call they are "Learn MIDI controller" and "Forget MIDI
    /// controller", and Forget names the controller that drives the parameter,
    /// as in "Forget CC 20 on channel 2". The labels that this call sets never
    /// name it, because Hapto writes that name in English.
    pub fn with_learn_texts(mut self, learn: impl Into<String>, forget: impl Into<String>) -> Self {
        self.texts = Some(LearnTexts {
            learn: learn.into(),
            forget: forget.into(),
        });
        self
    }

    /// Binds the values that the page shows and writes with `useValue`: the
    /// fields of `values`, the struct that the plugin names in
    /// [`Plugin::VALUES`](hapto_host::Plugin::VALUES), each keyed by its
    /// name. A value is state that is not a parameter. The page shows it
    /// whatever changed it, and the page's writes to it count as the user's.
    /// It writes none to a [`LiveValue`], which the plugin's processor
    /// writes. The [crate overview](crate) shows one.
    ///
    /// # Panics
    ///
    /// When `V` isn't the struct that `Plugin::VALUES` names, or the values
    /// were bound already.
    pub fn values<V: ValueFields>(mut self, values: &V) -> Self {
        assert!(
            self.values.is_none(),
            "the page's values are bound already, so call `values` once, with the struct that \
             `Plugin::VALUES` names"
        );
        let mut binding = Binding(BoundValues::new());
        self.parts.bind_values(values, &mut binding);
        self.values = Some(binding.0);
        self
    }

    /// Makes the editor that shows the page, for
    /// [`Plugin::editor`](hapto_host::Plugin::editor) to hand out: `None` on
    /// a platform with no WebView here, where the host shows its own
    /// controls, and for a page with no files that no dev server serves.
    /// [`Page`] shows one.
    ///
    /// # Panics
    ///
    /// When the plugin names a struct of values in
    /// [`Plugin::VALUES`](hapto_host::Plugin::VALUES), even one with no
    /// fields, and the page doesn't bind it with [`values`](Self::values).
    /// It panics on every system, even one with no WebView, so the mistake
    /// shows the first time the editor opens.
    pub fn into_editor(self) -> Option<Box<dyn Editor>> {
        assert!(
            self.values.is_some() || !self.parts.names_values(),
            "the plugin names values in `Plugin::VALUES`, but its page binds none, so call \
             `values` with the struct that it names before `into_editor`"
        );
        if self.assets.is_empty() && assets::dev_url().is_none() {
            return None;
        }
        #[cfg(hapto_webview)]
        {
            Some(Box::new(editor::PageEditor::new(self)))
        }
        #[cfg(not(hapto_webview))]
        {
            drop(self);
            None
        }
    }
}

/// The page's values, to which `EditorParts::bind_values` adds each field of
/// a struct.
struct Binding(BoundValues);

impl BindValue for Binding {
    fn value<T>(&mut self, key: &'static str, value: &Value<T>)
    where
        T: Clone + Serialize + DeserializeOwned + 'static,
    {
        self.0 = std::mem::take(&mut self.0).value(key, value);
    }

    fn live_value<T>(&mut self, key: &'static str, value: &LiveValue<T>)
    where
        T: Copy + PartialEq + Send + Serialize + 'static,
    {
        self.0 = std::mem::take(&mut self.0).live_value(key, value);
    }
}

impl std::fmt::Debug for Page {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Page")
            .field("plugin", &self.name)
            .field("size", &self.size)
            .field("values", &self.values)
            .field("accelerated", &self.accelerated)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{PAGE, PanelValues, panel, plain};

    #[test]
    fn the_dependency_tables_name_the_systems_that_the_build_script_lists() {
        hapto_testkit::systems::assert_target_tables_match(
            include_str!("../Cargo.toml"),
            env!("HAPTO_WEBVIEW_SYSTEMS"),
        );
    }

    #[test]
    fn a_page_is_an_editor_at_its_size_where_a_web_engine_exists() {
        let (parts, editor_parts, _) = panel();
        let page = Page::new(&editor_parts, PAGE).values(&PanelValues::new(&parts));
        assert_eq!(page.size, Page::SIZE);
        let size = Size {
            width: 300,
            height: 200,
        };
        let editor = page.with_size(size).into_editor();
        assert_eq!(editor.is_some(), cfg!(hapto_webview));
        if let Some(editor) = editor {
            assert_eq!(editor.size(), size, "nothing opens until the host attaches");
        }
    }

    #[test]
    fn a_page_with_no_files_is_an_editor_only_where_a_dev_server_serves_it() {
        let (parts, editor_parts, _) = panel();
        let editor = Page::new(&editor_parts, &[])
            .values(&PanelValues::new(&parts))
            .into_editor();
        // A debug build run with `HAPTO_PAGE_DEV_URL` set has a dev server.
        let served = assets::dev_url().is_some();
        assert_eq!(editor.is_some(), cfg!(hapto_webview) && served);
    }

    #[test]
    fn the_values_are_bound_by_their_fields_names() {
        let (parts, editor_parts, _) = panel();
        let values = PanelValues::new(&parts);
        let page = Page::new(&editor_parts, PAGE).values(&values);
        let keys = page
            .values
            .as_ref()
            .map(|bound| bound.keys().collect::<Vec<_>>());
        assert_eq!(keys, Some(vec!["name", "level"]));
    }

    #[test]
    #[should_panic(expected = "the page's values are bound already")]
    fn values_bound_twice_panic() {
        let (parts, editor_parts, _) = panel();
        let values = PanelValues::new(&parts);
        let _ = Page::new(&editor_parts, PAGE)
            .values(&values)
            .values(&values);
    }

    /// A struct of values that the panel doesn't name.
    #[derive(ValueFields)]
    struct Other {
        name: Value<String>,
    }

    #[test]
    #[should_panic(expected = "but its page binds none")]
    fn a_page_that_binds_none_of_the_values_that_the_plugin_names_panics() {
        let (_, editor_parts, _) = panel();
        let _ = Page::new(&editor_parts, &[]).into_editor();
    }

    #[test]
    fn a_page_of_a_plugin_that_names_no_values_binds_none() {
        let editor = Page::new(&plain(), PAGE).into_editor();
        assert_eq!(editor.is_some(), cfg!(hapto_webview));
    }

    #[test]
    #[should_panic(expected = "but the plugin's `Plugin::VALUES` names those of")]
    fn values_of_another_struct_panic() {
        let (parts, editor_parts, _) = panel();
        let other = Other {
            name: Value::new(String::new(), parts.set()),
        };
        let _ = Page::new(&editor_parts, PAGE).values(&other);
    }
}
