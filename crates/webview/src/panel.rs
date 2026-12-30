//! A page that belongs to a tool rather than to a plugin, such as the dev
//! host's bar and settings window. It opens in a window that the tool made,
//! through the same engine as a plugin's page. It has no dispatcher, so the
//! tool reads the messages that the page posts and runs scripts in the page
//! itself.

use std::cell::RefCell;
use std::fmt;
use std::path::Path;
use std::rc::Rc;

use hapto_host::Size;
use raw_window_handle::HasWindowHandle;

use crate::Asset;
use crate::platform::{Engine, Load, WebEngine as _};

/// A tool's page, at the top left of a window that the tool owns.
///
/// Thread: main, for each item.
pub struct Panel {
    engine: Engine,
    inbox: Rc<RefCell<Vec<String>>>,
}

impl fmt::Debug for Panel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Panel").finish_non_exhaustive()
    }
}

impl Panel {
    /// Opens the page whose files are `assets`, starting at their
    /// `index.html`, in `window`, sized to `size` logical pixels at `scale`.
    /// The page loads its own files, never the dev server that
    /// `HAPTO_PAGE_DEV_URL` names for a plugin's page.
    ///
    /// The engine keeps the page's data in `folder`, which `open` creates if
    /// it is missing. No other page may use the folder, because on Linux the
    /// pages that share a folder share one helper, which serves the files of
    /// the first page that it opened.
    ///
    /// # Errors
    ///
    /// Returns why the page didn't open, such as a folder that couldn't be
    /// made or a web engine that didn't start.
    pub fn open(
        window: &impl HasWindowHandle,
        assets: &'static [Asset],
        size: Size,
        scale: f64,
        folder: &Path,
    ) -> Result<Panel, String> {
        let inbox = Rc::new(RefCell::new(Vec::new()));
        let posted = Rc::clone(&inbox);
        let load = Load::new(folder.to_path_buf(), assets, move |message| {
            posted.borrow_mut().push(message);
        })?;
        let engine = Engine::open(load, window, size, scale)?;
        Ok(Panel { engine, inbox })
    }

    /// Sizes the page to `size` logical pixels at `scale`. A new scale needs a
    /// call too, because the page doesn't follow its screen's by itself.
    pub fn place(&self, size: Size, scale: f64) {
        self.engine.place(size, scale);
    }

    /// Runs `script` in the page.
    pub fn run(&self, script: &str) {
        self.engine.evaluate(script);
    }

    /// Returns the messages that the page posted since the last call.
    ///
    /// # Errors
    ///
    /// Returns why the page has gone, at the first call after the engine
    /// lost it. Only the engine on Linux, whose page runs in a helper
    /// process, reports a lost page.
    pub fn poll(&self) -> Result<Vec<String>, String> {
        match self.engine.poll() {
            Some(gone) => Err(gone),
            None => Ok(std::mem::take(&mut *self.inbox.borrow_mut())),
        }
    }
}
