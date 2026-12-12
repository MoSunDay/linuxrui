//! Invisible full-screen click-catcher surface (`m0-dismiss`) using `wp_viewporter`.
//!
//! Placed on `Layer::Top` strictly below `Layer::Overlay` interactive popups
//! (Wi-Fi, Volume, System Monitor, Brightness, Calendar, Power, Tray Menu) and
//! offset below the top/bottom bar so clicking anywhere on the desktop wallpaper
//! or another window immediately dismisses the open popup using only a 1×1 (4-byte)
//! transparent `wl_shm` buffer.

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

use crate::state::PanelState;

/// Bind optional `wp_viewporter` global (supported by Wayfire / wlroots).
pub fn bind_viewporter(globals: &GlobalList, qh: &QueueHandle<PanelState>) -> Option<WpViewporter> {
    globals.bind::<WpViewporter, _, _>(qh, 1..=1, ()).ok()
}

/// Transparent click-catcher layer surface mapped while an interactive popup is open.
pub struct BackdropSurface {
    pub surface: wl_surface::WlSurface,
    pub layer: LayerSurface,
    viewport: Option<WpViewport>,
    _pool: RawPool,
    buffer: Option<wl_buffer::WlBuffer>,
    pub closed: bool,
}

impl BackdropSurface {
    pub fn new(
        compositor: &CompositorState,
        layer_shell: &LayerShell,
        shm: &Shm,
        viewporter: Option<&WpViewporter>,
        qh: &QueueHandle<PanelState>,
        bar_height: u32,
        above_bar: bool,
    ) -> Result<Self, String> {
        let Some(vp) = viewporter else {
            return Err("wp_viewporter unavailable".into());
        };
        let surface = compositor.create_surface(qh);
        let layer = layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            Layer::Top,
            Some("m0-dismiss"),
            None,
        );
        layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        if above_bar {
            layer.set_margin(0, 0, bar_height as i32, 0);
        } else {
            layer.set_margin(bar_height as i32, 0, 0, 0);
        }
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
        Ok(Self {
            surface,
            layer,
            viewport,
            _pool: pool,
            buffer: Some(buffer),
            closed: false,
        })
    }

    /// Apply compositor-configured logical output dimensions via `wp_viewport`.
    pub fn on_configure(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if let Some(vp) = self.viewport.as_ref() {
            vp.set_destination(width as i32, height as i32);
        }
        if let Some(buf) = self.buffer.as_ref() {
            self.surface.attach(Some(buf), 0, 0);
            self.surface.damage_buffer(0, 0, 1, 1);
            self.surface.commit();
        }
    }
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

impl Dispatch<WpViewporter, ()> for PanelState {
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

impl Dispatch<WpViewport, ()> for PanelState {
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
