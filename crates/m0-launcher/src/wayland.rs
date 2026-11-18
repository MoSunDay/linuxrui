//! Wayland protocol state for the launcher popup: an Overlay layer-shell
//! surface, its wl_shm pool, and the wl_keyboard that drives navigation.
//!
//! This is the sctk state type (`EventQueue::dispatch_pending(&mut App)`);
//! slint-side effects (key queue, focus badge) are recorded here and applied
//! by the runner's tick, keeping the protocol handlers side-effect-light.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::SeatState;
use smithay_client_toolkit::shell::wlr_layer::{
    Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
    LayerSurfaceConfigure,
};
use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_registry,
    delegate_seat, delegate_shm, registry_handlers,
};
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_buffer, wl_keyboard, wl_output, wl_surface};
use wayland_client::{Connection, QueueHandle};

use crate::keys::KeyAction;
use crate::platform::PopupWindow;
use crate::spawn::Reaper;
use crate::ui_state::UiHub;

/// Distance from the top of the output to the popup, logical px.
pub const POPUP_MARGIN_TOP: i32 = 96;

/// One double-buffering slot: a wl_buffer plus its release flag.
pub struct BufferSlot {
    pub buffer: wl_buffer::WlBuffer,
    /// Flipped by this buffer's release event; the render tick polls it.
    pub free: Arc<AtomicBool>,
}

/// Actions requested by the UI callbacks, executed on the next tick.
/// Everything the protocol layer needs from the outside world lives here;
/// the runner owns the actual `LauncherPopup` component handle.
#[allow(
    dead_code,
    reason = "protocol objects are kept alive for their lifetime"
)]
pub struct App {
    /// The client connection; flushed explicitly after each commit so the
    /// compositor can answer with wl_buffer.release.
    pub conn: Connection,
    pub registry: RegistryState,
    pub output_state: OutputState,
    pub seat_state: SeatState,
    pub shm: Shm,
    pub compositor: CompositorState,
    pub surface: wl_surface::WlSurface,
    pub layer: LayerSurface,
    pub pool: RawPool,
    /// Two wl_shm buffers over one pool. Wlroots releases a wl_shm buffer
    /// only when the next commit replaces it, so a single reused buffer
    /// deadlocks repaints after the first frame; the slots alternate and
    /// each carries its own release flag.
    pub slots: Vec<BufferSlot>,
    /// Index of the slot currently attached at the compositor.
    pub attached: usize,
    pub size: (u32, u32),
    pub pending_size: Option<(u32, u32)>,
    /// The compositor closed the layer surface; exit.
    pub closed: bool,
    /// Requested process exit (code); set by Esc, Enter-spawn, or errors.
    pub quit: Option<i32>,
    pub keyboard: Option<wl_keyboard::WlKeyboard>,
    /// True while a wl_keyboard has entered our surface (drives FOCUS badge).
    pub keyboard_focus: bool,
    /// Keys translated by sctk/xkb, waiting for the next slint dispatch.
    pub key_queue: Vec<KeyAction>,
    /// Shared with the slint callbacks (activate / dismiss).
    pub ui_hub: Rc<RefCell<UiHub>>,
    /// Rows backing the popup list; looked up by index on activation.
    pub rows: Vec<crate::index::AppRow>,
    pub reaper: Reaper,
    pub window: PopupWindow,
    /// Queue handle for late object creation (the shm buffer).
    pub qh: QueueHandle<App>,
    /// The slint component handle, attached by the runner after creation.
    pub ui: slint::Weak<crate::LauncherPopup>,
    /// Timestamp of the first committed frame (inject timer origin).
    pub first_frame: Option<Instant>,
}

impl App {
    /// Bind globals and create the Overlay layer surface. The surface is
    /// anchored Top with a margin, centered horizontally by the compositor,
    /// requests exclusive keyboard interactivity and reserves no zone.
    #[allow(clippy::too_many_arguments, reason = "one-time wiring at startup")]
    pub fn new(
        conn: Connection,
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        width: u32,
        height: u32,
        window: PopupWindow,
        ui_hub: Rc<RefCell<UiHub>>,
        rows: Vec<crate::index::AppRow>,
    ) -> Result<Self, String> {
        let registry = RegistryState::new(globals);
        let output_state = OutputState::new(globals, qh);
        let seat_state = SeatState::new(globals, qh);
        let compositor =
            CompositorState::bind(globals, qh).map_err(|e| format!("no wl_compositor: {e}"))?;
        let shm_state = Shm::bind(globals, qh).map_err(|e| format!("no wl_shm: {e}"))?;
        let layer_shell =
            LayerShell::bind(globals, qh).map_err(|e| format!("no zwlr_layer_shell_v1: {e}"))?;

        let surface = compositor.create_surface(qh);
        let layer = layer_shell.create_layer_surface(
            qh,
            surface.clone(),
            Layer::Overlay,
            Some("m0-launcher"),
            None,
        );
        layer.set_anchor(Anchor::TOP);
        layer.set_margin(POPUP_MARGIN_TOP, 0, 0, 0);
        layer.set_exclusive_zone(-1);
        layer.set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
        layer.set_size(width, height);
        surface.commit();

        let pool = RawPool::new(64 * 1024, &shm_state).map_err(|e| format!("wl_shm pool: {e}"))?;

        Ok(Self {
            conn,
            registry,
            output_state,
            seat_state,
            shm: shm_state,
            compositor,
            surface,
            layer,
            pool,
            slots: Vec::new(),
            attached: usize::MAX,
            size: (width, height),
            pending_size: None,
            closed: false,
            quit: None,
            keyboard: None,
            keyboard_focus: false,
            key_queue: Vec::new(),
            ui_hub,
            rows,
            reaper: Reaper::default(),
            window,
            qh: qh.clone(),
            ui: slint::Weak::default(),
            first_frame: None,
        })
    }

    /// Apply a pending configure: sync slint's window size, rebuild the
    /// buffer when the popup size actually changed.
    pub fn apply_pending(&mut self) {
        if let Some(size) = self.pending_size.take() {
            if size != self.size {
                for slot in self.slots.drain(..) {
                    slot.buffer.destroy();
                }
                self.attached = usize::MAX;
                self.size = size;
                self.window
                    .set_size(slint::WindowSize::Physical(slint::PhysicalSize::new(
                        size.0, size.1,
                    )));
            }
        }
    }

    pub fn take_keys(&mut self) -> Vec<KeyAction> {
        std::mem::take(&mut self.key_queue)
    }

    pub fn request_quit(&mut self, code: i32) {
        if self.quit.is_none() {
            self.quit = Some(code);
        }
    }
}

impl LayerShellHandler for App {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.closed = true;
        self.request_quit(0);
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        let (w, h) = configure.new_size;
        // The popup always requests an explicit size; a zero axis means
        // "you choose", so keep the previous value.
        let width = if w == 0 { self.size.0 } else { w };
        let height = if h == 0 { self.size.1 } else { h };
        self.pending_size = Some((width, height));
    }
}

impl CompositorHandler for App {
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

    fn scale_factor_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_factor: i32,
    ) {
    }

    fn transform_changed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _new_transform: wayland_client::protocol::wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        // Redraws are dirty-driven (see runner::tick), not frame-callback
        // driven: the popup only repaints on selection/focus changes.
    }
}

impl OutputHandler for App {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }

    fn new_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wayland_client::protocol::wl_output::WlOutput,
    ) {
    }

    fn update_output(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wayland_client::protocol::wl_output::WlOutput,
    ) {
    }

    fn output_destroyed(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _output: wayland_client::protocol::wl_output::WlOutput,
    ) {
    }
}

impl ShmHandler for App {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl wayland_client::Dispatch<wl_buffer::WlBuffer, Arc<AtomicBool>> for App {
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

impl ProvidesRegistryState for App {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(App);
delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_seat!(App);
delegate_keyboard!(App);
