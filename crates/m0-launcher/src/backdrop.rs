//! Invisible full-screen click-catcher surface (`m0-dismiss`) using `wp_viewporter`.
//!
//! Placed on `Layer::Top` strictly below the `Layer::Overlay` launcher popup so
//! clicking or tapping anywhere outside the launcher card immediately dismisses
//! the launcher using only a 1×1 (4-byte) transparent `wl_shm` buffer.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use smithay_client_toolkit::compositor::CompositorState;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface,
};
use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::Shm;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_buffer, wl_shm, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

use crate::wayland::App;

/// Transparent click-catcher layer surface mapped behind the Overlay launcher popup.
pub struct BackdropSurface {
    pub surface: wl_surface::WlSurface,
    pub layer: LayerSurface,
    viewport: Option<WpViewport>,
    _pool: RawPool,
    buffer: Option<wl_buffer::WlBuffer>,
}

/// Pure routing decision for pointer/touch events across popup vs backdrop surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerRouting {
    /// Event targets the launcher popup surface: forward to Slint.
    Popup,
    /// Press/tap landed on the backdrop outside the popup: dismiss immediately.
    DismissOutside,
    /// Non-press backdrop event (motion/hover/release/scroll) or unknown surface: ignore.
    Ignore,
}

/// Decide how to handle a pointer/touch event given surface ownership and press state.
pub fn route_pointer_event(is_popup: bool, is_backdrop: bool, is_press: bool) -> PointerRouting {
    if is_backdrop {
        if is_press {
            PointerRouting::DismissOutside
        } else {
            PointerRouting::Ignore
        }
    } else if is_popup {
        PointerRouting::Popup
    } else {
        PointerRouting::Ignore
    }
}

/// Bind optional `wp_viewporter` global (supported by Wayfire / Sway / wlroots).
pub fn bind_viewporter(globals: &GlobalList, qh: &QueueHandle<App>) -> Option<WpViewporter> {
    globals.bind::<WpViewporter, _, _>(qh, 1..=1, ()).ok()
}

/// Create the full-screen transparent `m0-dismiss` surface on `Layer::Top`.
pub fn create_backdrop(
    compositor: &CompositorState,
    layer_shell: &LayerShell,
    shm: &Shm,
    viewporter: Option<&WpViewporter>,
    qh: &QueueHandle<App>,
) -> Result<BackdropSurface, String> {
    let Some(vp) = viewporter else {
        return Err("wp_viewporter unavailable".into());
    };
    let surface = compositor.create_surface(qh);
    let layer =
        layer_shell.create_layer_surface(qh, surface.clone(), Layer::Top, Some("m0-dismiss"), None);
    layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer.set_exclusive_zone(-1);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    layer.set_margin(0, 0, 0, 0);
    layer.set_size(0, 0);
    let viewport = Some(vp.get_viewport(&surface, qh, ()));
    surface.commit();

    let mut pool = RawPool::new(4096, shm).map_err(|e| format!("backdrop pool: {e}"))?;
    pool.mmap()[..4].fill(0);
    let buffer = pool.create_buffer(
        0,
        1,
        1,
        4,
        wl_shm::Format::Argb8888,
        Arc::new(AtomicBool::new(true)),
        qh,
    );
    Ok(BackdropSurface {
        surface,
        layer,
        viewport,
        _pool: pool,
        buffer: Some(buffer),
    })
}

/// Apply compositor-configured logical output dimensions via `wp_viewport`.
pub fn configure_backdrop(backdrop: &mut BackdropSurface, width: u32, height: u32) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    if let Some(vp) = backdrop.viewport.as_ref() {
        vp.set_destination(width as i32, height as i32);
    }
    if let Some(buf) = backdrop.buffer.as_ref() {
        backdrop.surface.attach(Some(buf), 0, 0);
        backdrop.surface.damage_buffer(0, 0, 1, 1);
        backdrop.surface.commit();
        return true;
    }
    false
}

/// Unmap and destroy the backdrop surface immediately on launcher exit.
pub fn destroy_backdrop(slot: &mut Option<BackdropSurface>) {
    if let Some(backdrop) = slot.take() {
        backdrop.surface.attach(None, 0, 0);
        backdrop.surface.commit();
        drop(backdrop);
    }
}

/// True when `surface` matches the active backdrop surface.
pub fn is_backdrop_surface(
    backdrop: Option<&BackdropSurface>,
    surface: &wl_surface::WlSurface,
) -> bool {
    backdrop.is_some_and(|b| b.surface == *surface)
}

/// True when `layer` matches the active backdrop layer surface.
pub fn is_backdrop_layer(backdrop: Option<&BackdropSurface>, layer: &LayerSurface) -> bool {
    backdrop.is_some_and(|b| b.layer == *layer)
}

impl Drop for BackdropSurface {
    fn drop(&mut self) {
        if let Some(vp) = self.viewport.take() {
            vp.destroy();
        }
        if let Some(buf) = self.buffer.take() {
            buf.destroy();
        }
    }
}

impl Dispatch<WpViewporter, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewporter,
        _event: <WpViewporter as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<WpViewport, ()> for App {
    fn event(
        _state: &mut Self,
        _proxy: &WpViewport,
        _event: <WpViewport as wayland_client::Proxy>::Event,
        _data: &(),
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backdrop_press_dismisses_and_non_press_is_ignored() {
        assert_eq!(
            route_pointer_event(false, true, true),
            PointerRouting::DismissOutside
        );
        assert_eq!(
            route_pointer_event(false, true, false),
            PointerRouting::Ignore
        );
    }

    #[test]
    fn popup_events_route_to_popup_and_unknown_surfaces_are_ignored() {
        assert_eq!(
            route_pointer_event(true, false, true),
            PointerRouting::Popup
        );
        assert_eq!(
            route_pointer_event(true, false, false),
            PointerRouting::Popup
        );
        assert_eq!(
            route_pointer_event(false, false, true),
            PointerRouting::Ignore
        );
        assert_eq!(
            route_pointer_event(false, false, false),
            PointerRouting::Ignore
        );
    }
}
