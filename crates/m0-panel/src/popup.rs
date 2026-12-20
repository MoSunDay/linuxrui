//! Frosted-glass layer-shell popup surface (tray menu, notification toast, power menu).
//!
//! Uses premultiplied `wl_shm::Format::Argb8888` buffers and optional Wayland
//! backdrop blur (`ext_background_effect_v1` / `org_kde_kwin_blur_manager`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use glass_ui::blur::{BlurManager, SurfaceBlur};
use smithay_client_toolkit::compositor::CompositorState;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerSurface,
};
use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::Shm;
use wayland_client::protocol::{wl_shm, wl_surface};
use wayland_client::QueueHandle;

use crate::state::{BufferSlot, PanelState};

/// Gap between the panel edge and floating glass popups, logical px.
const POPUP_GAP_PX: i32 = 8;
/// Right-edge screen margin for floating right-aligned popups.
const POPUP_RIGHT_MARGIN_PX: i32 = 12;

/// Where a popup sits relative to the bar's horizontal span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Left-pinned at `x` logical px, clamped so the popup fits inside `bar_width`.
    BelowChip { x: u32, bar_width: u32 },
    /// Right-pinned notification toast.
    BelowRightEdge,
    /// Right-pinned session / power dropdown menu.
    PowerMenu,
    /// Right-pinned interactive popover (calendar / notification center / brightness / sys / vol / net).
    Popover,
}

impl Placement {
    fn namespace(self) -> &'static str {
        match self {
            Placement::BelowChip { .. } => "m0-menu",
            Placement::BelowRightEdge => "m0-notify",
            Placement::PowerMenu => "m0-power",
            Placement::Popover => "m0-popover",
        }
    }
}

/// A mapped frosted-glass layer-shell popup.
pub struct PopupSurface {
    pub surface: wl_surface::WlSurface,
    pub layer: LayerSurface,
    blur_handle: Option<SurfaceBlur>,
    pool: RawPool,
    slots: Vec<BufferSlot>,
    attached: usize,
    pub size: (u32, u32),
    pub scale: u32,
    pub(crate) pending_size: Option<(u32, u32)>,
    configured: bool,
    pub closed: bool,
    pub(crate) frame_pending: bool,
    pub(crate) needs_configure_commit: bool,
}

impl PopupSurface {
    #[allow(clippy::too_many_arguments, reason = "one per layout input")]
    pub fn new(
        compositor: &CompositorState,
        layer_shell: &LayerShell,
        shm: &Shm,
        blur_mgr: &BlurManager,
        blur_enabled: bool,
        qh: &QueueHandle<PanelState>,
        placement: Placement,
        bar_height: u32,
        above_bar: bool,
        size: (u32, u32),
        scale: u32,
    ) -> Result<Self, String> {
        let surface = compositor.create_surface(qh);
        let layer_level = match placement {
            Placement::BelowRightEdge => Layer::Top,
            Placement::BelowChip { .. } | Placement::PowerMenu | Placement::Popover => {
                Layer::Overlay
            }
        };
        let layer = layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            layer_level,
            Some(placement.namespace()),
            None,
        );
        let vertical_offset = bar_height as i32 + POPUP_GAP_PX;
        let (v_anchor, top_m, bottom_m) = if above_bar {
            (Anchor::BOTTOM, 0, vertical_offset)
        } else {
            (Anchor::TOP, vertical_offset, 0)
        };
        let (anchor, right_m, left_m) = match placement {
            Placement::BelowChip { x, bar_width } => {
                let max_x = if bar_width > size.0 + POPUP_RIGHT_MARGIN_PX as u32 {
                    bar_width - size.0 - POPUP_RIGHT_MARGIN_PX as u32
                } else {
                    x
                };
                let clamped = x.min(max_x).max(POPUP_RIGHT_MARGIN_PX as u32);
                (Anchor::LEFT | v_anchor, 0, clamped as i32)
            }
            Placement::BelowRightEdge | Placement::PowerMenu | Placement::Popover => {
                (Anchor::RIGHT | v_anchor, POPUP_RIGHT_MARGIN_PX, 0)
            }
        };
        layer.set_anchor(anchor);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_margin(top_m, right_m, bottom_m, left_m);
        layer.set_size(size.0, size.1);

        let mut blur_handle = None;
        if blur_enabled {
            blur_mgr.apply(
                compositor.wl_compositor(),
                &surface,
                size.0 as i32,
                size.1 as i32,
                &mut blur_handle,
                qh,
            );
        }
        surface.commit();

        let pool = RawPool::new(64 * 1024, shm).map_err(|e| format!("popup pool: {e}"))?;
        Ok(Self {
            surface,
            layer,
            blur_handle,
            pool,
            slots: Vec::new(),
            attached: usize::MAX,
            size,
            scale: scale.clamp(1, 4),
            pending_size: None,
            configured: false,
            closed: false,
            frame_pending: false,
            needs_configure_commit: false,
        })
    }

    pub fn set_scale(&mut self, scale: u32) -> bool {
        let clamped = scale.clamp(1, 4);
        if clamped != self.scale {
            for slot in self.slots.drain(..) {
                slot.buffer.destroy();
            }
            self.attached = usize::MAX;
            self.scale = clamped;
            return true;
        }
        false
    }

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
            self.needs_configure_commit = true;
            return true;
        }
        false
    }

    /// Resize an existing popup surface in place (avoids destroy/recreate flicker
    /// when popover or notification content height changes dynamically). Resets
    /// `configured` and `frame_pending` so the popup waits cleanly for the
    /// compositor's matching `configure(new_size)` and paints once.
    pub fn resize_in_place(
        &mut self,
        compositor: &CompositorState,
        blur_mgr: &BlurManager,
        blur_enabled: bool,
        qh: &QueueHandle<PanelState>,
        new_size: (u32, u32),
    ) -> bool {
        if self.closed || new_size == self.size {
            return false;
        }
        for slot in self.slots.drain(..) {
            slot.buffer.destroy();
        }
        self.attached = usize::MAX;
        self.size = new_size;
        self.configured = false;
        self.pending_size = None;
        self.frame_pending = false;
        self.layer.set_size(new_size.0, new_size.1);
        if blur_enabled {
            blur_mgr.apply(
                compositor.wl_compositor(),
                &self.surface,
                new_size.0 as i32,
                new_size.1 as i32,
                &mut self.blur_handle,
                qh,
            );
        } else {
            BlurManager::clear(&mut self.blur_handle);
        }
        self.surface.commit();
        true
    }

    /// True when the popup is configured, not waiting on a compositor vsync
    /// frame callback (or owes a mandatory configure commit), and has a free SHM slot.
    pub fn can_draw(&self) -> bool {
        !self.closed
            && self.configured
            && (!self.frame_pending || self.needs_configure_commit)
            && (self.slots.is_empty()
                || (0..self.slots.len())
                    .any(|i| i != self.attached && self.slots[i].free.load(Ordering::SeqCst)))
    }

    /// Paint directly into a free double-buffered `wl_shm` slot without allocating
    /// an intermediate `Vec<u8>` or copying pixels. Replaces `RawPool` cleanly
    /// whenever slots were reset (preventing libwayland 1.20 `destroy->resize`
    /// protocol errors). Returns `Ok(false)` without invoking `paint` if busy.
    pub fn draw_with(
        &mut self,
        shm: &Shm,
        qh: &QueueHandle<PanelState>,
        paint: impl FnOnce(&mut [u8], u32, u32, u32),
    ) -> Result<bool, String> {
        if !self.can_draw() {
            return Ok(false);
        }
        let (w, h) = self.size;
        let s = self.scale.clamp(1, 4);
        let bw = w * s;
        let bh = h * s;
        let stride = bw as usize * 4;
        let frame_bytes = stride * bh as usize;
        if self.slots.is_empty() {
            let bytes = (frame_bytes * 2).max(4096);
            self.pool = RawPool::new(bytes, shm)
                .map_err(|e| format!("popup pool alloc: {e}"))?;
            for slot in 0..2 {
                let free = Arc::new(AtomicBool::new(true));
                let buffer = self.pool.create_buffer(
                    (slot * frame_bytes) as i32,
                    bw as i32,
                    bh as i32,
                    stride as i32,
                    wl_shm::Format::Argb8888,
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
        let mmap = self.pool.mmap();
        paint(&mut mmap[slot * frame_bytes..(slot + 1) * frame_bytes], w, h, s);
        let buffer = self.slots[slot].buffer.clone();
        self.attached = slot;
        self.surface.set_buffer_scale(s as i32);
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, bw as i32, bh as i32);
        if !self.frame_pending {
            self.surface.frame(qh, self.surface.clone());
            self.frame_pending = true;
        }
        self.needs_configure_commit = false;
        self.surface.commit();
        Ok(true)
    }

    /// Unmap and free in wlroots 0.17 safe order: blur & buffers first, then role object.
    pub fn destroy(mut self) {
        BlurManager::clear(&mut self.blur_handle);
        for slot in self.slots.drain(..) {
            slot.buffer.destroy();
        }
        drop(self.layer);
    }
}
