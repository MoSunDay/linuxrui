//! Wayland protocol state for the panel: layer-shell surface lifecycle plus
//! the shared-memory pool that backs the rendered frames.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use smithay_client_toolkit::seat::touch::TouchHandler;
use smithay_client_toolkit::seat::{Capability, SeatHandler, SeatState};
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_layer, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, delegate_touch, registry_handlers,
};
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_buffer, wl_output, wl_pointer, wl_seat, wl_surface, wl_touch};
use wayland_client::{Connection, QueueHandle};

use crate::tasklist::TasklistState;
use glass_ui::blur::{BlurManager, SurfaceBlur};

/// Protocol-facing panel state. The main loop polls `dirty`/`closed` and
/// redraws when the clock second flips or a configure resized the bar.
#[derive(Debug)]
/// One double-buffering slot: a wl_buffer plus its release flag.
pub struct BufferSlot {
    pub buffer: wl_buffer::WlBuffer,
    /// Flipped by this buffer's release event; the draw pass polls it.
    pub free: Arc<AtomicBool>,
}

#[allow(
    dead_code,
    reason = "compositor/layer are kept alive for the protocol object lifetime"
)]
pub struct PanelState {
    pub registry: RegistryState,
    pub output_state: OutputState,
    pub shm: Shm,
    pub pool: RawPool,
    /// Two wl_shm buffers over the pool. Wlroots releases a wl_shm buffer
    /// only when the next commit replaces it, so a single reused buffer
    /// would deadlock repaints after the first frame; the slots alternate
    /// and each carries its own release flag (T2.3 probe finding).
    pub slots: Vec<BufferSlot>,
    /// Index of the slot currently attached at the compositor.
    pub attached: usize,
    pub surface: wl_surface::WlSurface,
    // Held (never read) on purpose: dropping LayerSurface would send
    // wl_display.sync-destroy for the zwlr_layer_surface_v1 and unmap the bar.
    pub layer: LayerSurface,
    pub compositor: CompositorState,
    pub size: (u32, u32),
    pub scale: u32,
    pub pending_size: Option<(u32, u32)>,
    pub closed: bool,
    pub dirty: bool,
    pub frame_pending: bool,
    pub popup_scale_dirty: bool,
    /// T4.2: wlr-foreign-toplevel tasklist (hidden+diagnosed when the
    /// compositor lacks the protocol; see tasklist.rs).
    pub tasklist: TasklistState,
    /// T4.4: seat globals; the pointer is bound when the capability
    /// appears (headless sway always has one).
    pub seat_state: SeatState,
    pub seat: Option<wl_seat::WlSeat>,
    pub pointer: Option<wl_pointer::WlPointer>,
    pub touch: Option<wl_touch::WlTouch>,
    /// T4.4: pointer/touch samples drained by the main loop.
    pub pointer_log: Vec<PointerSample>,
    /// T4.4: menu popup surface, when a menu is open.
    pub popup: Option<crate::popup::PopupSurface>,
    /// T4.5: notification popup surface, when a notification shows.
    pub notify_popup: Option<crate::popup::PopupSurface>,
    /// Session / power dropdown popup surface.
    pub power_popup: Option<crate::popup::PopupSurface>,
    /// Interactive popover surface (calendar / notification center / brightness).
    pub popover_popup: Option<crate::popup::PopupSurface>,
    /// Invisible full-screen click-catcher mapped while any interactive popup is open.
    pub backdrop: Option<crate::backdrop::BackdropSurface>,
    pub viewporter: Option<wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter>,
    /// T4.4: the layer-shell global the popup is created from.
    pub shell: LayerShell,
    /// Optional client-requested Wayland backdrop blur (ext-background-effect / KWin).
    pub blur: BlurManager,
    pub bar_blur: Option<SurfaceBlur>,
    pub bar_blur_key: Option<(u32, u32, bool)>,
}

/// Which surface a pointer sample landed on.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerTarget {
    Bar,
    /// The tray-menu popup (T4.4).
    Menu,
    /// The notification popup (T4.5).
    Notify,
    /// The session / power dropdown popup.
    Power,
    /// Interactive popover (calendar / notification center / brightness).
    Popover,
    /// Invisible click-catcher over desktop & windows below the bar.
    Backdrop,
    Other,
}

/// One drained pointer sample: surface-local coordinates plus the
/// event kind, button code, and scroll delta.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerSample {
    pub target: PointerTarget,
    pub x: f64,
    pub y: f64,
    pub kind: SampleKind,
    pub button: u32,
    pub scroll_y: f64,
}

#[allow(dead_code, reason = "constructed by the wl_pointer dispatch impl")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    Enter,
    Leave,
    Motion,
    Press,
    Release,
    Scroll,
}

/// Merge an incoming layer-surface configure into the current size.
///
/// A zero dimension means "you choose": keep the previous width so a
/// re-configure cannot shrink the bar, and fall back to the output width
/// when there is no previous width yet (first configure already zero).
fn merged_size(current: (u32, u32), incoming: (u32, u32), output_width: u32) -> (u32, u32) {
    let width = match (incoming.0, current.0) {
        (0, 0) => output_width,
        (0, prev) => prev,
        (w, _) => w,
    };
    let height = if incoming.1 == 0 {
        current.1
    } else {
        incoming.1
    };
    (width, height)
}

impl PanelState {
    /// Bind every global the panel needs and create the edge-anchored
    /// layer surface. `edge` is the vertical edge (Top or Bottom, T5.1);
    /// the bar always spans the full output width.
    pub fn new(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        height: u32,
        edge: Anchor,
    ) -> Result<Self, String> {
        let registry = RegistryState::new(globals);
        let output_state = OutputState::new(globals, qh);
        let compositor = CompositorState::bind(globals, qh)
            .map_err(|e| format!("wl_compositor unavailable: {e}"))?;
        let shm = Shm::bind(globals, qh).map_err(|e| format!("wl_shm unavailable: {e}"))?;
        let layer_shell =
            LayerShell::bind(globals, qh).map_err(|e| format!("layer-shell unavailable: {e}"))?;
        let seat_state = SeatState::new(globals, qh);
        let blur = BlurManager::bind(globals, qh);
        let viewporter = crate::backdrop::bind_viewporter(globals, qh);
        let initial_seat = seat_state.seats().next();

        let surface = compositor.create_surface(qh);
        let layer = layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            Layer::Top,
            Some("m0-panel"),
            None,
        );
        layer.set_anchor(edge | Anchor::LEFT | Anchor::RIGHT);
        layer.set_exclusive_zone(height as i32);
        layer.set_keyboard_interactivity(KeyboardInteractivity::None);
        layer.set_size(0, height);
        surface.commit();
        // Start with a small pool; the main loop resizes once configured.
        // Note: sctk acks configure events itself before our handler runs.
        let pool = RawPool::new(64 * 1024, &shm).map_err(|e| format!("wl_shm pool: {e}"))?;
        Ok(Self {
            registry,
            output_state,
            compositor,
            shm,
            pool,
            surface,
            layer,
            slots: Vec::new(),
            attached: usize::MAX,
            size: (0, height),
            scale: 1,
            pending_size: None,
            closed: false,
            dirty: true,
            frame_pending: false,
            popup_scale_dirty: false,
            tasklist: TasklistState::bind(globals, qh),
            seat_state,
            seat: initial_seat,
            pointer: None,
            touch: None,
            pointer_log: Vec::new(),
            popup: None,
            notify_popup: None,
            power_popup: None,
            popover_popup: None,
            backdrop: None,
            viewporter,
            shell: layer_shell,
            blur,
            bar_blur: None,
            bar_blur_key: None,
        })
    }

    /// Drain queued pointer samples (T4.4).
    pub fn take_pointer(&mut self) -> Vec<PointerSample> {
        std::mem::take(&mut self.pointer_log)
    }

    /// Apply a pending configure: drop the old buffer when the size changed.
    ///
    /// T5.5: on a size change the pool is **replaced**, not resized —
    /// resizing the same pool after destroying a buffer the compositor
    /// has committed trips libwayland 1.20's pool accounting
    /// (`invalid width, height or stride` → fatal protocol error), which
    /// live height/position edits used to hit every time. Repro and the
    /// ordering matrix: `src/bin/t55-pool-repro.rs`
    /// (destroy→resize fails; resize→destroy and fresh pool pass).
    pub fn apply_pending(&mut self) {
        if let Some(size) = self.pending_size.take() {
            if size != self.size {
                self.reset_buffers(size, self.scale);
            }
            self.dirty = true;
        }
    }

    fn popup_mut_for(&mut self, surface: &wl_surface::WlSurface) -> Option<&mut crate::popup::PopupSurface> {
        if let Some(p) = self.popup.as_mut().filter(|p| p.surface == *surface) {
            return Some(p);
        }
        if let Some(p) = self.notify_popup.as_mut().filter(|p| p.surface == *surface) {
            return Some(p);
        }
        if let Some(p) = self.power_popup.as_mut().filter(|p| p.surface == *surface) {
            return Some(p);
        }
        self.popover_popup.as_mut().filter(|p| p.surface == *surface)
    }

    fn reset_buffers(&mut self, size: (u32, u32), scale: u32) {
        for slot in self.slots.drain(..) {
            slot.buffer.destroy();
        }
        self.attached = usize::MAX;
        self.size = size;
        self.scale = scale.clamp(1, 4);
        let bw = (size.0 as usize) * (self.scale as usize);
        let bh = (size.1 as usize) * (self.scale as usize);
        let bytes = (bw * bh * 4 * 2).max(64 * 1024);
        match RawPool::new(bytes, &self.shm) {
            Ok(pool) => self.pool = pool,
            Err(e) => {
                eprintln!("m0-panel: POOL_RESET_ERR kind=io detail={e}");
            }
        }
        self.dirty = true;
    }
}

impl LayerShellHandler for PanelState {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, layer: &LayerSurface) {
        if layer != &self.layer {
            // A popup's surface: unmap request honored, the owning
            // state closes with it.
            if let Some(p) = self.popup.as_mut() {
                if layer == &p.layer {
                    p.closed = true;
                }
            }
            if let Some(p) = self.notify_popup.as_mut() {
                if layer == &p.layer {
                    p.closed = true;
                }
            }
            if let Some(p) = self.power_popup.as_mut() {
                if layer == &p.layer {
                    p.closed = true;
                }
            }
            if let Some(p) = self.popover_popup.as_mut() {
                if layer == &p.layer {
                    p.closed = true;
                }
            }
            if let Some(b) = self.backdrop.as_mut() {
                if layer == &b.layer {
                    b.closed = true;
                }
            }
            return;
        }
        self.closed = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        if layer != &self.layer {
            // Popup echoes: exact sizes; zero dims echo nothing sane.
            let mut routed = false;
            if let Some(p) = self.popup.as_mut() {
                if layer == &p.layer {
                    let (w, h) = configure.new_size;
                    if w > 0 && h > 0 {
                        p.pending_size = Some((w, h));
                    }
                    routed = true;
                }
            }
            if !routed {
                if let Some(p) = self.notify_popup.as_mut() {
                    if layer == &p.layer {
                        let (w, h) = configure.new_size;
                        if w > 0 && h > 0 {
                            p.pending_size = Some((w, h));
                        }
                        routed = true;
                    }
                }
            }
            if !routed {
                if let Some(p) = self.power_popup.as_mut() {
                    if layer == &p.layer {
                        let (w, h) = configure.new_size;
                        if w > 0 && h > 0 {
                            p.pending_size = Some((w, h));
                        }
                        routed = true;
                    }
                }
            }
            if !routed {
                if let Some(p) = self.popover_popup.as_mut() {
                    if layer == &p.layer {
                        let (w, h) = configure.new_size;
                        if w > 0 && h > 0 {
                            p.pending_size = Some((w, h));
                        }
                        routed = true;
                    }
                }
            }
            if !routed {
                if let Some(b) = self.backdrop.as_mut() {
                    if layer == &b.layer {
                        let (w, h) = configure.new_size;
                        b.on_configure(w, h);
                    }
                }
            }
            return;
        }
        let (w, h) = configure.new_size;
        // Zero width means "you choose" for left+right anchored bars: keep
        // the previous width, or the output width when nothing was set yet.
        let output_width = self
            .output_state
            .outputs()
            .next()
            .and_then(|output| self.output_state.info(&output))
            .and_then(|info| {
                info.logical_size.map(|(w, _)| w.max(0) as u32).or_else(|| {
                    info.modes
                        .iter()
                        .find(|m| m.current)
                        .map(|m| m.dimensions.0.max(0) as u32)
                })
            })
            .unwrap_or(0);
        self.pending_size = Some(merged_size(self.size, (w, h), output_width));
    }
}

impl CompositorHandler for PanelState {
    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        new_factor: i32,
    ) {
        let factor = (new_factor.max(1) as u32).min(4);
        if *surface == self.surface {
            if factor != self.scale {
                self.reset_buffers(self.size, factor);
            }
        } else if let Some(p) = self.popup_mut_for(surface) {
            if p.set_scale(factor) {
                self.popup_scale_dirty = true;
            }
        }
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        if *surface == self.surface {
            self.frame_pending = false;
        } else if let Some(p) = self.popup_mut_for(surface) {
            p.frame_pending = false;
        }
    }

    fn surface_enter(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _output: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for PanelState {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wl_output::WlOutput,
    ) {
    }
}

impl ShmHandler for PanelState {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

// WlBuffer release events flip the shared flag the main loop polls.
impl wayland_client::Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for PanelState {
    fn event(
        _state: &mut Self,
        _proxy: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        data: &Arc<AtomicBool>,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            data.store(true, Ordering::SeqCst);
        }
    }
}

impl ProvidesRegistryState for PanelState {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    // registry_handlers! fills in runtime_add_global / runtime_remove_global
    // by delegating to the states registered above.
    registry_handlers![OutputState, SeatState];
}

// T4.4 seat/pointer: bind wl_pointer when the capability appears; the
// samples land in the drainable log the main loop feeds the menu with.
impl SeatHandler for PanelState {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }

    fn new_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {
        // Seats that exist at bind time never route through here
        // (SeatState binds them directly); capability changes below are
        // what create the pointer, including the virtual pointer the
        // T4.4 harness injects through (headless seats otherwise have
        // no pointer capability at all).
    }

    fn new_capability(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if self.seat.is_none() {
            self.seat = Some(seat.clone());
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            match self.seat_state.get_pointer(qh, &seat) {
                Ok(pointer) => self.pointer = Some(pointer),
                Err(e) => eprintln!("m0-panel: MENU_POINTER_FAILED reason={e}"),
            }
        }
        if capability == Capability::Touch && self.touch.is_none() {
            if let Ok(touch) = self.seat_state.get_touch(qh, &seat) {
                self.touch = Some(touch);
            }
        }
    }

    fn remove_capability(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer {
            if let Some(pointer) = self.pointer.take() {
                pointer.release();
            }
            self.push_bar_leave();
        }
        if capability == Capability::Touch {
            if let Some(touch) = self.touch.take() {
                touch.release();
            }
        }
    }

    fn remove_seat(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _seat: wl_seat::WlSeat) {
        self.pointer = None;
        self.touch = None;
        self.push_bar_leave();
    }
}

impl PanelState {
    fn push_bar_leave(&mut self) {
        self.pointer_log.push(PointerSample {
            target: PointerTarget::Bar,
            x: -1.0,
            y: -1.0,
            kind: SampleKind::Leave,
            button: 0,
            scroll_y: 0.0,
        });
    }

    fn target_for_surface(&self, surface: &wl_surface::WlSurface) -> PointerTarget {
        if *surface == self.surface {
            PointerTarget::Bar
        } else if self.popup.as_ref().is_some_and(|p| *surface == p.surface) {
            PointerTarget::Menu
        } else if self
            .notify_popup
            .as_ref()
            .is_some_and(|p| *surface == p.surface)
        {
            PointerTarget::Notify
        } else if self
            .power_popup
            .as_ref()
            .is_some_and(|p| *surface == p.surface)
        {
            PointerTarget::Power
        } else if self
            .popover_popup
            .as_ref()
            .is_some_and(|p| *surface == p.surface)
        {
            PointerTarget::Popover
        } else if self
            .backdrop
            .as_ref()
            .is_some_and(|b| *surface == b.surface)
        {
            PointerTarget::Backdrop
        } else {
            PointerTarget::Other
        }
    }
}

impl TouchHandler for PanelState {
    fn down(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _serial: u32,
        _time: u32,
        surface: wl_surface::WlSurface,
        _id: i32,
        position: (f64, f64),
    ) {
        let target = self.target_for_surface(&surface);
        // Touchscreen interaction should never leave a stale pointer hover highlighted on the bar.
        self.push_bar_leave();
        // Linux BTN_LEFT (272) so touchscreen taps behave identically to left-clicks.
        self.pointer_log.push(PointerSample {
            target,
            x: position.0,
            y: position.1,
            kind: SampleKind::Press,
            button: 272,
            scroll_y: 0.0,
        });
    }

    fn up(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _serial: u32,
        _time: u32,
        _id: i32,
    ) {
    }

    fn motion(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _time: u32,
        _id: i32,
        _position: (f64, f64),
    ) {
    }

    fn shape(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _id: i32,
        _major: f64,
        _minor: f64,
    ) {
    }

    fn orientation(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _touch: &wl_touch::WlTouch,
        _id: i32,
        _orientation: f64,
    ) {
    }

    fn cancel(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _touch: &wl_touch::WlTouch) {}
}

impl PointerHandler for PanelState {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            let target = self.target_for_surface(&event.surface);
            let (kind, button, scroll_y) = match event.kind {
                PointerEventKind::Enter { .. } => (SampleKind::Enter, 0, 0.0),
                PointerEventKind::Leave { .. } => (SampleKind::Leave, 0, 0.0),
                PointerEventKind::Motion { .. } => (SampleKind::Motion, 0, 0.0),
                PointerEventKind::Press { button, .. } => (SampleKind::Press, button, 0.0),
                PointerEventKind::Release { button, .. } => (SampleKind::Release, button, 0.0),
                PointerEventKind::Axis { vertical, .. } => {
                    let dy = if vertical.discrete != 0 {
                        vertical.discrete as f64
                    } else {
                        vertical.absolute
                    };
                    if dy.abs() < 0.01 {
                        continue;
                    }
                    (SampleKind::Scroll, 0, dy)
                }
            };
            self.pointer_log.push(PointerSample {
                target,
                x: event.position.0,
                y: event.position.1,
                kind,
                button,
                scroll_y,
            });
        }
    }
}

delegate_registry!(PanelState);
delegate_seat!(PanelState);
delegate_pointer!(PanelState);
delegate_touch!(PanelState);
delegate_compositor!(PanelState);
delegate_output!(PanelState);
delegate_shm!(PanelState);
delegate_layer!(PanelState);
glass_ui::delegate_blur!(PanelState);

#[cfg(test)]
mod tests {
    use super::merged_size;

    #[test]
    fn nonzero_configure_passes_through() {
        assert_eq!(merged_size((1280, 42), (640, 42), 1280), (640, 42));
        assert_eq!(merged_size((0, 42), (1280, 48), 1280), (1280, 48));
    }

    #[test]
    fn zero_width_keeps_previous_width() {
        // T2.2 review P0: a zero-width re-configure used to collapse to a
        // 1px bar on first configure; it must keep the previous width.
        assert_eq!(merged_size((1280, 42), (0, 42), 640), (1280, 42));
    }

    #[test]
    fn first_zero_configure_falls_back_to_output_width() {
        assert_eq!(merged_size((0, 42), (0, 42), 1280), (1280, 42));
        // Without any output knowledge the bar stays unconfigured (the
        // draw loop guards on width > 0) instead of mapping 1px wide.
        assert_eq!(merged_size((0, 42), (0, 42), 0), (0, 42));
    }

    #[test]
    fn zero_height_keeps_previous_height() {
        assert_eq!(merged_size((1280, 42), (1280, 0), 0), (1280, 42));
    }
}
