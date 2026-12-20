//! Wayland protocol state for the frosted-glass `m0-settings` window:
//! xdg-shell toplevel (CSD rounded glass), `Argb8888` double-buffered wl_shm,
//! optional Wayland backdrop blur, `wl_keyboard` + `wl_pointer` input.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use glass_ui::blur::{BlurManager, SurfaceBlur};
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
    delegate_compositor, delegate_keyboard, delegate_output, delegate_pointer, delegate_registry,
    delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use text_core::FontStack;
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{
    wl_buffer, wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface,
};
use wayland_client::{Connection, QueueHandle};

use crate::messages::Lang;
use crate::model::SettingsModel;
use crate::view::{self, HoverState};

/// Pointer sample queued from `wl_pointer` for the main event loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerInput {
    Move {
        x: f64,
        y: f64,
    },
    Leave,
    Press {
        x: f64,
        y: f64,
        button: u32,
        serial: u32,
    },
    Release {
        button: u32,
    },
    Scroll {
        x: f64,
        y: f64,
        dy: f64,
    },
}

pub struct BufferSlot {
    pub buffer: wl_buffer::WlBuffer,
    pub free: Arc<AtomicBool>,
}

type FrameCacheKey = (
    crate::model::Edits,
    usize,
    crate::model::Page,
    bool,
    Lang,
    u32,
    u32,
    u32,
    u64,
);

#[allow(
    dead_code,
    reason = "protocol objects are kept alive for their lifetime"
)]
pub struct App {
    pub conn: Connection,
    pub registry: RegistryState,
    pub seat_state: SeatState,
    pub seat: Option<wl_seat::WlSeat>,
    pub output_state: OutputState,
    pub shm: Shm,
    pub compositor: CompositorState,
    pub surface: wl_surface::WlSurface,
    pub window: XdgWindow,
    pub pool: RawPool,
    pub slots: Vec<BufferSlot>,
    pub attached: usize,
    pub size: (u32, u32),
    pub scale: u32,
    pub pending_size: Option<(u32, u32)>,
    pub configured: bool,
    pub closed: bool,
    pub quit: Option<i32>,
    pub keyboard: Option<wl_keyboard::WlKeyboard>,
    pub pointer: Option<wl_pointer::WlPointer>,
    pub keyboard_focus: bool,
    pub key_queue: Vec<crate::model::Key>,
    pub pointer_queue: Vec<PointerInput>,
    pub hover: HoverState,
    pub blur: BlurManager,
    pub surface_blur: Option<SurfaceBlur>,
    pub blur_key: Option<(u32, u32, bool)>,
    pub dirty: bool,
    pub frame_pending: bool,
    pub needs_configure_commit: bool,
    pub first_frame: Option<Instant>,
    cached_frame: Option<(FrameCacheKey, view::Frame)>,
}

impl App {
    pub fn new(
        conn: Connection,
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        let registry = RegistryState::new(globals);
        let seat_state = SeatState::new(globals, qh);
        let initial_seat = seat_state.seats().next();
        let output_state = OutputState::new(globals, qh);
        let compositor =
            CompositorState::bind(globals, qh).map_err(|e| format!("no wl_compositor: {e}"))?;
        let shm_state = Shm::bind(globals, qh).map_err(|e| format!("no wl_shm: {e}"))?;
        let blur = BlurManager::bind(globals, qh);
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
            seat: initial_seat,
            output_state,
            shm: shm_state,
            compositor,
            surface,
            window,
            pool,
            slots: Vec::new(),
            attached: usize::MAX,
            size: (width, height),
            scale: 1,
            pending_size: None,
            configured: false,
            closed: false,
            quit: None,
            keyboard: None,
            pointer: None,
            keyboard_focus: false,
            key_queue: Vec::new(),
            pointer_queue: Vec::new(),
            hover: HoverState::default(),
            blur,
            surface_blur: None,
            blur_key: None,
            dirty: true,
            frame_pending: false,
            needs_configure_commit: false,
            first_frame: None,
            cached_frame: None,
        })
    }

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
            self.needs_configure_commit = true;
        }
    }

    pub fn take_keys(&mut self) -> Vec<crate::model::Key> {
        std::mem::take(&mut self.key_queue)
    }

    pub fn take_pointer(&mut self) -> Vec<PointerInput> {
        std::mem::take(&mut self.pointer_queue)
    }

    pub fn start_interactive_move(&self, serial: u32) {
        if let Some(seat) = self.seat.as_ref() {
            self.window.move_(seat, serial);
        }
    }

    pub fn request_quit(&mut self, code: i32) {
        if self.quit.is_none() {
            self.quit = Some(code);
        }
    }

    pub fn buffer_free(&self) -> bool {
        (!self.frame_pending || self.needs_configure_commit)
            && (self.slots.is_empty()
                || (0..self.slots.len())
                    .any(|i| i != self.attached && self.slots[i].free.load(Ordering::SeqCst)))
    }

    pub fn draw(
        &mut self,
        model: &SettingsModel,
        lang: Lang,
        fonts: &FontStack,
        font_gen: u64,
        qh: &QueueHandle<Self>,
    ) -> Result<bool, String> {
        let (w, h) = self.size;
        if w == 0 || h == 0 {
            return Ok(false);
        }
        let s = self.scale.clamp(1, 4);
        let bw = w * s;
        let bh = h * s;
        let stride = bw as i32 * 4;
        let frame_bytes = (bw * bh * 4) as usize;
        if self.slots.is_empty() {
            // Allocate a fresh RawPool whenever slots were destroyed (size or
            // scale change) to avoid libwayland 1.20 `destroy->resize` crashes.
            let bytes = (frame_bytes * 2).max(4096);
            self.pool = RawPool::new(bytes, &self.shm)
                .map_err(|e| format!("pool alloc failed ({e})"))?;
            for slot in 0..2 {
                let free = Arc::new(AtomicBool::new(true));
                let buffer = self.pool.create_buffer(
                    (slot * frame_bytes) as i32,
                    bw as i32,
                    bh as i32,
                    stride,
                    wayland_client::protocol::wl_shm::Format::Argb8888,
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

        let blur_key = (w, h, model.edits.blur);
        if self.blur_key != Some(blur_key) {
            if model.edits.blur {
                self.blur.apply(
                    self.compositor.wl_compositor(),
                    &self.surface,
                    w as i32,
                    h as i32,
                    &mut self.surface_blur,
                    qh,
                );
            } else {
                BlurManager::clear(&mut self.surface_blur);
            }
            self.blur_key = Some(blur_key);
        }

        let cache_key: FrameCacheKey = (
            model.edits.clone(),
            model.focus,
            model.page,
            model.saved_flash,
            lang,
            w,
            h,
            s,
            font_gen,
        );
        let needs_layout = self
            .cached_frame
            .as_ref()
            .is_none_or(|(k, _)| *k != cache_key);
        if needs_layout {
            let built = view::layout_rows_scaled(model, lang, fonts, w, h, s);
            self.cached_frame = Some((cache_key, built));
        }
        let frame = &self.cached_frame.as_ref().expect("cached frame").1;
        let mmap = self.pool.mmap();
        view::paint(
            frame,
            self.hover,
            &mut mmap[slot * frame_bytes..(slot + 1) * frame_bytes],
        );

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
        new_factor: i32,
    ) {
        let factor = (new_factor.max(1) as u32).min(4);
        if factor != self.scale {
            for slot in self.slots.drain(..) {
                slot.buffer.destroy();
            }
            self.attached = usize::MAX;
            self.scale = factor;
            self.dirty = true;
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
        _surface: &wl_surface::WlSurface,
        _time: u32,
    ) {
        self.frame_pending = false;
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
        let width = configure.new_size.0.map(|w| w.get()).unwrap_or(self.size.0);
        let height = configure.new_size.1.map(|h| h.get()).unwrap_or(self.size.1);
        self.configured = true;
        self.pending_size = Some((width, height));
        self.dirty = true;
    }
}

delegate_registry!(App);
delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_pointer!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
glass_ui::delegate_blur!(App);
