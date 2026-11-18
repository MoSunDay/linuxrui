//! The custom Slint platform: a software renderer window with no winit.
//!
//! `MinimalSoftwareWindow` is the whole adapter; the calloop event loop in
//! `runner` drives it (dispatches events, calls the renderer into the wl_shm
//! pool). This answers the M1 selection-risk question ADR 0004 records:
//! Slint runs fine when the platform integration owns the event loop.

use std::rc::Rc;

use slint::platform::software_renderer::MinimalSoftwareWindow;
use slint::platform::{Platform, PlatformError, WindowAdapter};

/// The window handle every subsystem shares.
pub type PopupWindow = Rc<MinimalSoftwareWindow>;

/// Build the shared window. Call `set_platform` with the result before any
/// Slint component is created.
pub fn new_window() -> PopupWindow {
    // NewBuffer: each render starts from a cleared frame; we never rely on
    // the previous pool contents, so partial-buffer bookkeeping is off.
    MinimalSoftwareWindow::new(slint::platform::software_renderer::RepaintBufferType::NewBuffer)
}

/// Install the software-rendering platform for this process.
pub fn install(window: PopupWindow) -> Result<(), String> {
    struct SoftwarePopupPlatform {
        window: PopupWindow,
    }

    impl Platform for SoftwarePopupPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            // Single-window popup: every component shares the one adapter.
            Ok(self.window.clone())
        }
    }

    slint::platform::set_platform(Box::new(SoftwarePopupPlatform { window }))
        .map_err(|e| format!("failed to install slint platform: {e:?}"))
}
