//! The dev host's windows: the main one, the bar across its top and the
//! plugin's view below, and the settings window beside it, which a close
//! hides, so it opens again as it was.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use hapto_host::Size;
use hapto_host::vst3::ChildWindow;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowId};

use super::layout;
use super::panel::{BAR_PAGE, Panel, SETTINGS_PAGE};
use super::{DevHost, PageState, SettingsWindow};
use crate::app::{EditorShown, Side, beside, minimized};
use crate::keyboard::Keyboard;

impl DevHost {
    /// Opens the main window: the plugin's view, sized as it asks, below the
    /// bar. With no view, the bar fills it, and the settings window opens
    /// too, since it holds the plugin's parameters.
    pub(super) fn open_window(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let (width, height) = layout::NO_EDITOR;
        let attributes = Window::default_attributes()
            .with_title(format!("{} - dev host", self.about.name))
            .with_inner_size(LogicalSize::new(width, height))
            .with_visible(false);
        let window = event_loop.create_window(attributes).context("the window")?;
        let scale = window.scale_factor();
        let mut view = self.hosted.view();
        if let Some(view) = &view {
            let _scaled = view.set_scale(scale as f32);
            // A view that cannot resize fixes the window's size, so no part
            // of the window is left uncovered beside or below it.
            window.set_resizable(view.can_resize());
            if let Some((width, height)) = view.size() {
                fit(&window, width, height);
            }
        }
        let size = logical(window.inner_size(), scale);
        let mut placed = layout::lay_out(size.width, size.height, view.is_some());
        self.editor = if view.is_some() {
            EditorShown::Open
        } else {
            EditorShown::None
        };
        if let (Some(shown), Some(rect)) = (&view, placed.view) {
            let (x, y, width, height) = rect.scaled(ChildWindow::units_per_logical_pixel(scale));
            let frame = ChildWindow::new(&window, x, y, width, height)
                .context("the system refused the view's window")?;
            match shown.attach(&frame) {
                Ok(()) => self.frame = Some(frame),
                // As if the plugin had none, so the bar says so, the window
                // is laid out without a view, and the settings window opens.
                Err(error) => {
                    eprintln!("{}: the editor did not open: {error}", self.about.name);
                    view = None;
                    drop(frame);
                    window.set_resizable(true);
                    placed = layout::lay_out(size.width, size.height, false);
                    self.editor = EditorShown::Failed;
                }
            }
        }
        self.bar = Some(Panel::open(&BAR_PAGE, &window, placed.bar, &self.session)?);
        window.set_visible(true);
        let has_view = view.is_some();
        self.view = view;
        self.window = Some(window);
        self.open_keyboard(event_loop);
        if !has_view {
            self.open_settings(event_loop)?;
        }
        Ok(())
    }

    /// Opens the keyboard below the main window, if the run has one. The dev
    /// host runs on without one that didn't open, and a line says why.
    fn open_keyboard(&mut self, event_loop: &ActiveEventLoop) {
        let Some(link) = &self.keys else {
            return;
        };
        let (name, beside) = (self.about.name, self.window.as_ref());
        let (session, dev) = (&self.session, self.dev);
        match Keyboard::open(event_loop, name, beside, session, dev, Arc::clone(link)) {
            Ok(keyboard) => self.keyboard = Some(keyboard),
            Err(error) => eprintln!("{name}: the keyboard did not open: {error:#}"),
        }
    }

    /// Opens the settings window beside the main one, or shows it and
    /// brings it to the front when it is open already.
    pub(super) fn open_settings(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        if let Some(settings) = &self.settings {
            settings.window.set_visible(true);
            settings.window.focus_window();
            return Ok(());
        }
        let (width, height) = layout::SETTINGS;
        let mut attributes = Window::default_attributes()
            .with_title(format!("{} - dev host settings", self.about.name))
            .with_inner_size(LogicalSize::new(width, height));
        let main = self.window.as_ref();
        if let Some(at) = main.and_then(|main| beside(main, Side::Right)) {
            attributes = attributes.with_position(at);
        }
        let window = event_loop
            .create_window(attributes)
            .context("the settings window")?;
        let size = logical(window.inner_size(), window.scale_factor());
        let panel = Panel::open(&SETTINGS_PAGE, &window, size, &self.session)?;
        self.settings = Some(SettingsWindow {
            panel,
            window,
            page: PageState::Loading,
        });
        Ok(())
    }

    /// Whether `id` is the settings window's.
    pub(super) fn is_settings(&self, id: WindowId) -> bool {
        self.settings.as_ref().is_some_and(|s| s.window.id() == id)
    }

    /// Handles an event of the settings window: a close hides it, and a new
    /// size or scale fills it with its page again.
    pub(super) fn settings_event(&self, event: WindowEvent) {
        let Some(settings) = &self.settings else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => settings.window.set_visible(false),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                let scale = settings.window.scale_factor();
                let size = logical(settings.window.inner_size(), scale);
                settings.panel.place(size, scale);
            }
            _ => {}
        }
    }

    /// Lays the main window out for its new `size`: the bar across the top,
    /// and the view, in its window, below it, resized where it resizes.
    pub(super) fn resized(&self, size: PhysicalSize<u32>) {
        let Some(window) = self.window.as_ref().filter(|_| !minimized(size)) else {
            return;
        };
        let scale = window.scale_factor();
        let size = logical(size, scale);
        let placed = layout::lay_out(size.width, size.height, self.view.is_some());
        if let Some(bar) = &self.bar {
            bar.place(placed.bar, scale);
        }
        if let (Some(frame), Some(rect)) = (&self.frame, placed.view) {
            let (x, y, width, height) = rect.scaled(ChildWindow::units_per_logical_pixel(scale));
            frame.place(x, y, width, height);
            if let Some(view) = self.view.as_ref().filter(|view| view.can_resize()) {
                let _resized = view.resize(width, height);
            }
        }
    }

    /// Resizes the main window for a size the view asked its frame for, as a
    /// host does.
    pub(super) fn follow_the_view(&self) {
        let (Some(view), Some(window)) = (&self.view, &self.window) else {
            return;
        };
        if let Some(&(width, height)) = view.resizes().last() {
            fit(window, width, height);
        }
    }
}

/// Sizes `window` for a view of `width` by `height` in a child window's
/// units, with the bar above it.
fn fit(window: &Window, width: i32, height: i32) {
    let factor = ChildWindow::units_per_logical_pixel(window.scale_factor());
    let (width, height) = layout::window_for(
        layout::unscaled(width, factor),
        layout::unscaled(height, factor),
    );
    let _resized = window.request_inner_size(LogicalSize::new(width, height));
}

/// Returns `size` in logical pixels at `scale`.
fn logical(size: PhysicalSize<u32>, scale: f64) -> Size {
    let size: LogicalSize<u32> = size.to_logical(scale);
    Size {
        width: size.width,
        height: size.height,
    }
}
