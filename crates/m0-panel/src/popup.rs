//! T4.4 menu popup surface: a second Top|LEFT layer surface that drops
//! just below the tray chip it belongs to, with its own shm pool and
//! the same double-buffering rules as the bar. Created on menu open,
//! destroyed on close; `state.rs` routes configure/closed to it by
//! LayerSurface equality.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use smithay_client_toolkit::compositor::CompositorState;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface,
};
use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::Shm;
use wayland_client::protocol::{wl_shm, wl_surface};
use wayland_client::QueueHandle;

use crate::state::{BufferSlot, PanelState};

/// Where a popup sits relative to the bar's horizontal span (T4.4 menus
/// pin under their tray chip; T4.5 notifications pin to the right edge).
/// The vertical side (below/above) comes from the bar's own anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Left-pinned, `x` logical pixels from the output's left edge.
    BelowChip { x: u32 },
    /// Right-pinned to the output's right edge.
    BelowRightEdge,
}

impl Placement {
    fn namespace(self) -> &'static str {
        match self {
            Placement::BelowChip { .. } => "m0-menu",
            Placement::BelowRightEdge => "m0-notify",
        }
    }
}

/// A mapped menu popup. `draw` refuses until the compositor echoed the
/// initial configure (layer-shell requires the ack before attach), and
/// `closed` mirrors a server-side close the main loop must honor.
pub struct PopupSurface {
    // Bare handle for attach/damage/commit only: dropping it sends
    // nothing on the wire; the wl_surface is owned and destroyed by
    // `layer` (see `destroy`).
    pub surface: wl_surface::WlSurface,
    // Dropping it unmaps and destroys the wl_surface it owns, role
    // object first, then the surface (see `destroy`).
    pub layer: LayerSurface,
    pool: RawPool,
    slots: Vec<BufferSlot>,
    attached: usize,
    /// Size as acknowledged; the popup sets an exact size so the echo
    /// matches what was requested.
    pub size: (u32, u32),
    pub(crate) pending_size: Option<(u32, u32)>,
    configured: bool,
    pub closed: bool,
}

impl PopupSurface {
    /// Map a popup whose top-left sits at (chip_x, bar_height) of the
    /// output, overlaying everything (exclusive zone -1). `above_bar`
    /// flips the vertical side (T5.1): a Top bar drops popups below it,
    /// a Bottom bar hangs them above; the margin keeps the bar's own
    /// height clear either way.
    #[allow(clippy::too_many_arguments, reason = "one per layout input")]
    pub fn new(
        compositor: &CompositorState,
        layer_shell: &LayerShell,
        shm: &Shm,
        qh: &QueueHandle<PanelState>,
        placement: Placement,
        bar_height: u32,
        above_bar: bool,
        size: (u32, u32),
    ) -> Result<Self, String> {
        let surface = compositor.create_surface(qh);
        let layer = layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            Layer::Top,
            Some(placement.namespace()),
            None,
        );
        // Vertical side from the bar's own anchor; horizontal side (and
        // left margin) from the placement.
        let (v_anchor, top_m, bottom_m) = if above_bar {
            (Anchor::BOTTOM, 0, bar_height as i32)
        } else {
            (Anchor::TOP, bar_height as i32, 0)
        };
        let (anchor, left_m) = match placement {
            Placement::BelowChip { x } => (Anchor::LEFT | v_anchor, x as i32),
            Placement::BelowRightEdge => (Anchor::RIGHT | v_anchor, 0),
        };
        let margin = (top_m, 0, bottom_m, left_m);
        layer.set_anchor(anchor);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        // set_margin(top, right, bottom, left).
        layer.set_margin(margin.0, margin.1, margin.2, margin.3);
        layer.set_size(size.0, size.1);
        surface.commit();
        let pool = RawPool::new(64 * 1024, shm).map_err(|e| format!("popup pool: {e}"))?;
        Ok(Self {
            surface,
            layer,
            pool,
            slots: Vec::new(),
            attached: usize::MAX,
            size,
            pending_size: None,
            configured: false,
            closed: false,
        })
    }

    /// Apply a configure echo: ready-to-draw once, resized never
    /// (popup sizes are exact and set only at open).
    pub fn apply_pending(&mut self) -> bool {
        if let Some(size) = self.pending_size.take() {
            if size != self.size {
                for slot in self.slots.drain(..) {
                    slot.buffer.destroy();
                }
                self.attached = usize::MAX;
                self.size = size;
            }
            self.configured = true;
            return true;
        }
        false
    }

    /// Blit one popup frame: same slot alternation as the bar (a single
    /// reused wl_shm buffer would deadlock repaints, T2.3 probe).
    /// Returns false while no buffer is free (retry next tick) or the
    /// surface is not ready/closed.
    pub fn draw(&mut self, qh: &QueueHandle<PanelState>, pixels: &[u8]) -> Result<bool, String> {
        if self.closed || !self.configured {
            return Ok(false);
        }
        let (w, h) = self.size;
        let stride = w as usize * 4;
        let frame_bytes = stride * h as usize;
        self.pool
            .resize(frame_bytes * 2)
            .map_err(|e| format!("popup pool resize: {e}"))?;
        if self.slots.is_empty() {
            for slot in 0..2 {
                let free = Arc::new(AtomicBool::new(true));
                let buffer = self.pool.create_buffer(
                    (slot * frame_bytes) as i32,
                    w as i32,
                    h as i32,
                    stride as i32,
                    wl_shm::Format::Xrgb8888,
                    free.clone(),
                    qh,
                );
                self.slots.push(BufferSlot { buffer, free });
            }
        }
        let Some(slot) = (0..self.slots.len())
            .find(|i| *i != self.attached && self.slots[*i].free.load(Ordering::SeqCst))
        else {
            return Ok(false);
        };
        self.slots[slot].free.store(false, Ordering::SeqCst);
        let n = pixels.len().min(frame_bytes);
        self.pool.mmap()[slot * frame_bytes..slot * frame_bytes + n].copy_from_slice(&pixels[..n]);
        let buffer = self.slots[slot].buffer.clone();
        self.attached = slot;
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w as i32, h as i32);
        self.surface.commit();
        Ok(true)
    }

    /// Unmap and free everything: buffers first, then the layer surface.
    /// Dropping `LayerSurface` is the whole teardown: its Drop sends
    /// `zwlr_layer_surface_v1.destroy`, then the `wl_surface` it owns
    /// (sctk `compositor::Surface`) is destroyed as well, role first as
    /// wlroots 0.17 requires. sway 1.9 (the ubuntu-24.04 CI image,
    /// wlroots 0.17.1) treats the reverse as a fatal "surface was
    /// destroyed before its role object" error (the old surface-first
    /// order killed the panel there, in the menu/notify groups); sway 1.7
    /// (the host harness, wlroots 0.15) has no such check. `surface` is a
    /// bare handle: a second `wl_surface.destroy` would only hit the
    /// dead proxy, so none is sent. Called on menu/notification close.
    pub fn destroy(mut self) {
        for slot in self.slots.drain(..) {
            slot.buffer.destroy();
        }
        drop(self.layer);
    }
}
