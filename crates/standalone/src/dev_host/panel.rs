//! The dev host's pages, the bar and the settings window, which
//! `hapto-webview` shows at the top left of a window as it shows a plugin's
//! page.

use anyhow::{Result, anyhow};
use hapto_host::Size;
use hapto_webview::Asset;
use winit::window::Window;

use super::message::Message;
use crate::session::Session;

/// One of the dev host's pages: the name that its errors give it, the
/// folder in the session for its browser data, and its files. No two pages
/// share a folder.
pub(super) struct Page {
    name: &'static str,
    folder: &'static str,
    assets: &'static [Asset],
}

/// The bar across the top of the main window.
pub(super) const BAR_PAGE: Page = Page {
    name: "the dev host's bar",
    folder: "bar",
    assets: &[Asset {
        path: "index.html",
        bytes: include_bytes!("bar.html"),
    }],
};

/// The settings window's page.
pub(super) const SETTINGS_PAGE: Page = Page {
    name: "the dev host's settings",
    folder: "settings",
    assets: &[Asset {
        path: "index.html",
        bytes: include_bytes!("settings.html"),
    }],
};

/// A page of the dev host's in one of its windows.
pub(crate) struct Panel {
    page: &'static Page,
    shown: hapto_webview::Panel,
}

impl Panel {
    /// Opens `page` in `window`, sized to `size` logical pixels, with its
    /// browser data in the session's folder. The folder is the session's,
    /// not one beside the app, because `cargo hapto dev` runs a copy of the
    /// app under a new name each time.
    ///
    /// # Errors
    ///
    /// Returns why the page didn't open, such as no WebView2 runtime on
    /// Windows, or no helper beside the app on Linux.
    pub(crate) fn open(
        page: &'static Page,
        window: &Window,
        size: Size,
        session: &Session,
    ) -> Result<Panel> {
        let folder = session.path(page.folder);
        hapto_webview::Panel::open(window, page.assets, size, window.scale_factor(), &folder)
            .map(|shown| Panel { page, shown })
            .map_err(|reason| anyhow!("{}: {reason}", page.name))
    }

    /// Fits it to `size` logical pixels at `scale`, as its window resizes.
    pub(crate) fn place(&self, size: Size, scale: f64) {
        self.shown.place(size, scale);
    }

    /// Returns the messages that the page posted since the last call.
    ///
    /// # Errors
    ///
    /// Returns why the page has gone, at the first call after the web
    /// engine lost it.
    pub(crate) fn poll(&self) -> Result<Vec<Message>> {
        let posted = self
            .shown
            .poll()
            .map_err(|gone| anyhow!("{}: the page is gone, because {gone}", self.page.name))?;
        Ok(posted
            .iter()
            .filter_map(|text| Message::read(text))
            .collect())
    }

    /// Runs `script` in the page: its `update`, with what it shows.
    pub(crate) fn run(&self, script: &str) {
        self.shown.run(script);
    }
}
