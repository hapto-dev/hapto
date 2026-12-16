//! The keyboard's window: its page, the keys that the page posts, and the
//! keys that it is told to light.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow};
use hapto_host::Size;
use hapto_webview::{Asset, Panel};
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use super::{Lights, Link, Note, Posted, Sender};
use crate::session::Session;

/// The window's size when it opens, in logical pixels: three octaves.
const SIZE: Size = Size {
    width: 700,
    height: 140,
};

/// The page's folder in the session, for its browser data.
const FOLDER: &str = "keyboard";

/// The file in a dev session that says the author closed the keyboard, so a
/// restart after a rebuild doesn't open it again. `cargo hapto dev` removes
/// it when it starts.
const CLOSED: &str = "keyboard-closed";

/// The keyboard's page.
const PAGE: &[Asset] = &[Asset {
    path: "index.html",
    bytes: include_bytes!("keyboard.html"),
}];

/// The keyboard, open in a window of its own.
pub(crate) struct Keyboard {
    panel: Panel,
    window: Window,
    sender: Sender,
    lights: Lights,
    /// Where [`CLOSED`] goes, under `cargo hapto dev`.
    closed: Option<PathBuf>,
    /// Whether the page is lost, so it is polled no more.
    gone: bool,
}

impl Keyboard {
    /// Returns whether the app shows a keyboard: only for a plugin that
    /// takes MIDI, and under `cargo hapto dev`, where `dev` is set, only
    /// until the author closes it in that run of the command.
    pub(crate) fn wanted(takes_midi: bool, dev: bool, session: &Session) -> bool {
        takes_midi && !(dev && session.path(CLOSED).exists())
    }

    /// Opens the keyboard of the plugin `name` below the window `beside`,
    /// without taking the focus from it, to play through `link`. Under
    /// `cargo hapto dev`, where `dev` is set, a close is kept in `session`.
    ///
    /// # Errors
    ///
    /// Returns why the window or its page didn't open, such as no WebView2
    /// runtime on Windows, or no helper beside the app on Linux.
    pub(crate) fn open(
        event_loop: &ActiveEventLoop,
        name: &str,
        beside: Option<&Window>,
        session: &Session,
        dev: bool,
        link: Arc<Link>,
    ) -> Result<Keyboard> {
        let mut attributes = Window::default_attributes()
            .with_title(format!("{name} - keyboard"))
            .with_inner_size(LogicalSize::new(SIZE.width, SIZE.height))
            .with_active(false);
        if let Some(main) = beside
            && let Ok(at) = main.outer_position()
        {
            let below = i32::try_from(main.outer_size().height).unwrap_or(0);
            attributes = attributes.with_position(PhysicalPosition::new(at.x, at.y + below));
        }
        let window = event_loop
            .create_window(attributes)
            .context("the keyboard's window")?;
        let scale = window.scale_factor();
        let size = logical(window.inner_size(), scale);
        let panel = Panel::open(&window, PAGE, size, scale, &session.path(FOLDER))
            .map_err(|reason| anyhow!("the keyboard's page: {reason}"))?;
        Ok(Keyboard {
            panel,
            window,
            sender: Sender::new(link),
            lights: Lights::default(),
            closed: dev.then(|| session.path(CLOSED)),
            gone: false,
        })
    }

    /// Returns whether `id` is the keyboard's window.
    pub(crate) fn is(&self, id: WindowId) -> bool {
        self.window.id() == id
    }

    /// Handles an event of the window: a close hides it for the session
    /// and ends its notes, and a resize fills it with its page again.
    pub(crate) fn event(&mut self, event: &WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.window.set_visible(false);
                self.release();
                if let Some(closed) = &self.closed
                    && let Err(error) = std::fs::write(closed, "")
                {
                    eprintln!("the keyboard: {}: {error}", closed.display());
                }
            }
            WindowEvent::Resized(size) => {
                let scale = self.window.scale_factor();
                self.panel.place(logical(*size, scale), scale);
            }
            _ => {}
        }
    }

    /// Plays the keys that the page posted since the last tick, and tells
    /// the page which keys to light when they changed. A page that is lost
    /// ends its notes, as a close does.
    pub(crate) fn tick(&mut self) {
        self.sender.settle();
        if self.gone {
            return;
        }
        let posted = match self.panel.poll() {
            Ok(posted) => posted,
            Err(why) => {
                eprintln!("the keyboard: its page is gone, because {why}");
                self.gone = true;
                self.release();
                return;
            }
        };
        for message in posted.iter().filter_map(|text| Posted::read(text)) {
            match message {
                Posted::Ready => self.lights.forget_shown(),
                Posted::Note(note) => {
                    if self.lights.play(note) {
                        self.sender.play(note);
                    }
                }
            }
        }
        self.sender.heard(|note| self.lights.hear(note));
        if let Some(keys) = self.lights.changed()
            && let Ok(list) = serde_json::to_string(&keys)
        {
            self.panel.run(&format!("light({list})"));
        }
    }

    /// Ends each note that the keyboard itself holds.
    fn release(&mut self) {
        for key in self.lights.release().iter() {
            self.sender.play(Note::Off(key));
        }
    }
}

/// Returns `size` in logical pixels at `scale`.
fn logical(size: PhysicalSize<u32>, scale: f64) -> Size {
    let size: LogicalSize<u32> = size.to_logical(scale);
    Size {
        width: size.width,
        height: size.height,
    }
}
