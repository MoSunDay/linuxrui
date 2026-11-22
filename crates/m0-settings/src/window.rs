//! Wayland protocol state for the settings window (T5.4): an xdg-shell
//! toplevel (no decorations, ADR 0005 style), two alternating wl_shm
//! slots, and the wl_keyboard feeding the pure reducer. Structure
//! follows m0-launcher's `wayland.rs` and m0-panel's draw path; all
//! decisions live in `model.rs`/`view.rs`, this file is glue only.
//! Seat/keyboard event impls live in `seat.rs` (400-line cap).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use smithay_client_toolkit::compositor::{CompositorHandler, CompositorState};
use smithay_client_toolkit::output::{OutputHandler, OutputState};
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::SeatState;
use smithay_client_toolkit::shell::xdg::window::{
    Window as XdgWindow, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_keyboard, delegate_output, delegate_registry, delegate_seat,
    delegate_shm, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use text_core::FontStack;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_buffer, wl_keyboard, wl_output, wl_surface};
use wayland_client::{Connection, QueueHandle};

use crate::messages::Lang;
use crate::model::SettingsModel;
use crate::view;

/// One double-buffering slot: a wl_buffer plus its release flag (wlr
/// releases a wl_shm buffer only when the next commit replaces it).
pub struct BufferSlot {
    pub buffer: wl_buffer::WlBuffer,
    pub free: Arc<AtomicBool>,
}

/// The sctk state type; thin protocol object, no business logic.
#[allow(
    dead_code,
    reason = "protocol objects are kept alive for their lifetime"
)]
pub struct App {
    pub conn: Connection,
    pub registry: RegistryState,
    pub seat_state: SeatState,
    pub output_state: OutputState,
    pub shm: Shm,
    pub compositor: CompositorState,
    pub surface: wl_surface::WlSurface,
    pub window: XdgWindow,
    pub pool: RawPool,
    pub slots: Vec<BufferSlot>,
    pub attached: usize,
    pub size: (u32, u32),
    pub pending_size: Option<(u32, u32)>,
    /// First xdg configure arrived; buffers may attach from now on.
    pub configured: bool,
    pub closed: bool,
    pub quit: Option<i32>,
    pub keyboard: Option<wl_keyboard::WlKeyboard>,
    pub keyboard_focus: bool,
    /// Keys (from wl_keyboard or the injector) waiting for the next tick.
    pub key_queue: Vec<crate::model::Key>,
    /// Repaint needed (focus move, edit, flash).
    pub dirty: bool,
    /// First committed frame timestamp (inject timer origin, READY token).
    pub first_frame: Option<Instant>,
}

impl App {
    /// Bind globals and create the toplevel (before the dispatch loop).
    pub fn new(
        conn: Connection,
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let registry = RegistryState::new(globals);
        let seat_state = SeatState::new(globals, qh);
        let output_state = OutputState::new(globals, qh);
        let compositor =
            CompositorState::bind(globals, qh).map_err(|e| format!("no wl_compositor: {e}"))?;
        let shm_state = Shm::bind(globals, qh).map_err(|e| format!("no wl_shm: {e}"))?;
        let surface = compositor.create_surface(qh);
        let xdg_shell = XdgShell::bind(globals, qh).map_err(|e| format!("no xdg_wm_base: {e}"))?;
        let window = xdg_shell.create_window(surface.clone(), WindowDecorations::ClientOnly, qh);
        window.set_title("Settings");
        window.set_app_id("m0-settings");
        window.set_min_size(Some((width, height)));
        window.commit();
        let pool = RawPool::new(64 * 1024, &shm_state).map_err(|e| format!("wl_shm pool: {e}"))?;
        Ok(Self {
            conn,
            registry,
            seat_state,
            output_state,
            shm: shm_state,
            compositor,
            surface,
            window,
            pool,
            slots: Vec::new(),
            attached: usize::MAX,
            size: (width, height),
            pending_size: None,
            configured: false,
            closed: false,
            quit: None,
            keyboard: None,
            keyboard_focus: false,
            key_queue: Vec::new(),
            dirty: true,
            first_frame: None,
        })
    }

    /// Apply a pending configure; rebuild slots when the size changed.
    pub fn apply_pending(&mut self) {
        if let Some(size) = self.pending_size.take() {
            if size != self.size {
                for slot in self.slots.drain(..) {
                    slot.buffer.destroy();
                }
                self.attached = usize::MAX;
                self.size = size;
                self.dirty = true;
            }
        }
    }

    pub fn take_keys(&mut self) -> Vec<crate::model::Key> {
        std::mem::take(&mut self.key_queue)
    }

    pub fn request_quit(&mut self, code: i32) {
        if self.quit.is_none() {
            self.quit = Some(code);
        }
    }

    /// True when a commit is possible (a free slot other than the
    /// attached one, or nothing committed yet).
    pub fn buffer_free(&self) -> bool {
        self.slots.is_empty()
            || (0..self.slots.len())
                .any(|i| i != self.attached && self.slots[i].free.load(Ordering::SeqCst))
    }

    /// Render one frame through the pure view layer and commit it.
    /// Returns `true` when this was the first committed frame.
    pub fn draw(
        &mut self,
        model: &SettingsModel,
        lang: Lang,
        fonts: &FontStack,
        qh: &QueueHandle<Self>,
    ) -> Result<bool, String> {
        let (w, h) = self.size;
        if w == 0 || h == 0 {
            return Ok(false);
        }
        let stride = w as i32 * 4;
        let frame_bytes = (w * h * 4) as usize;
        self.pool
            .resize(frame_bytes * 2)
            .map_err(|e| format!("pool resize failed ({e})"))?;
        if self.slots.is_empty() {
            for slot in 0..2 {
                let free = Arc::new(AtomicBool::new(true));
                let buffer = self.pool.create_buffer(
                    (slot * frame_bytes) as i32,
                    w as i32,
                    h as i32,
                    stride,
                    wayland_client::protocol::wl_shm::Format::Xrgb8888,
                    free.clone(),
                    qh,
                );
                self.slots.push(BufferSlot { buffer, free });
            }
        }
        let slot = (0..self.slots.len())
            .find(|i| *i != self.attached && self.slots[*i].free.load(Ordering::SeqCst))
            .ok_or("no free shm slot (all buffers busy at compositor)")?;
        self.slots[slot].free.store(false, Ordering::SeqCst);

        let frame = view::layout_rows(model, lang, fonts, w, h);
        let mut pixels = vec![0u8; frame_bytes];
        view::paint(&frame, &view::DARK, &mut pixels);
        self.pool.mmap()[slot * frame_bytes..(slot + 1) * frame_bytes].copy_from_slice(&pixels);

        let buffer = self.slots[slot].buffer.clone();
        self.attached = slot;
        self.surface.attach(Some(&buffer), 0, 0);
        self.surface.damage_buffer(0, 0, w as i32, h as i32);
        self.surface.commit();
        self.conn
            .flush()
            .map_err(|e| format!("flush after commit failed ({e})"))?;
        let first = self.first_frame.is_none();
        self.first_frame.get_or_insert_with(Instant::now);
        Ok(first)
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
        _new_transform: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        // Redraws are dirty-driven from the tick loop, not frame-callback
        // driven (same policy as m0-launcher/m0-panel).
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

impl OutputHandler for App {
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

impl WindowHandler for App {
    fn request_close(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _window: &XdgWindow) {
        self.closed = true;
        self.request_quit(0);
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _window: &XdgWindow,
        configure: WindowConfigure,
        _serial: u32,
    ) {
        // Floating toplevels are told to pick their own size (a None
        // axis); keep the design size in that case.
        let width = configure.new_size.0.map(|w| w.get()).unwrap_or(self.size.0);
        let height = configure.new_size.1.map(|h| h.get()).unwrap_or(self.size.1);
        self.pending_size = Some((width.max(1), height.max(1)));
        self.configured = true;
    }
}

delegate_registry!(App);
delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
