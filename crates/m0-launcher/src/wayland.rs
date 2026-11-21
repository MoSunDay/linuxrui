//! Wayland protocol state for the launcher popup: its shell surface
//! (Overlay layer-shell by default, xdg-shell toplevel via --mode window,
//! see ADR 0005), the wl_shm pool, and the wl_keyboard that drives input.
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
use smithay_client_toolkit::shell::xdg::window::{
    Window as XdgWindow, WindowConfigure, WindowDecorations, WindowHandler,
};
use smithay_client_toolkit::shell::xdg::XdgShell;
use smithay_client_toolkit::shell::WaylandSurface;
use smithay_client_toolkit::shm::raw::RawPool;
use smithay_client_toolkit::shm::{Shm, ShmHandler};
use smithay_client_toolkit::{
    delegate_compositor, delegate_keyboard, delegate_layer, delegate_output, delegate_registry,
    delegate_seat, delegate_shm, delegate_xdg_shell, delegate_xdg_window, registry_handlers,
};
use wayland_client::globals::GlobalList;
use wayland_client::protocol::{wl_buffer, wl_keyboard, wl_output, wl_seat, wl_surface};
use wayland_client::{Connection, QueueHandle};

use crate::activation::ActivationState;
use crate::keys::KeyAction;
use crate::mode::SurfaceMode;
use crate::platform::PopupWindow;
use crate::singleton;
use crate::spawn::Reaper;
use crate::ui_state::{SessionState as UiSession, UiHub};

/// Distance from the top of the output to the popup, logical px.
pub const POPUP_MARGIN_TOP: i32 = 96;

/// One double-buffering slot: a wl_buffer plus its release flag.
pub struct BufferSlot {
    pub buffer: wl_buffer::WlBuffer,
    /// Flipped by this buffer's release event; the render tick polls it.
    pub free: Arc<AtomicBool>,
}

/// The role object carrying the popup surface. Both variants share the
/// surface + wl_shm render path in the runner; only configure/close events
/// differ.
pub enum ShellSurface {
    /// wlr-layer-shell Overlay, top-anchored, exclusive keyboard focus.
    Layer(LayerSurface),
    /// Plain xdg-shell toplevel without decorations (ADR 0005).
    Window(XdgWindow),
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
    pub shell: ShellSurface,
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
    /// Previous tick's focus state; detects the true->false transition that
    /// commits an open IME composition (headless runs never focus).
    pub had_keyboard_focus: bool,
    /// Query/UI session state: IME guard, filtered rows, frequencies.
    pub session: UiSession,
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
    /// xdg-activation state: manager, one-shot token vault, parked
    /// launch awaiting its token (T3.3, `activation.rs`).
    pub activation: ActivationState,
    /// The seat that owns `keyboard`, for token serial attribution.
    pub seat: Option<wl_seat::WlSeat>,
    /// Serial of the last wl_keyboard event (enter/key); the activation
    /// token request binds to it (§5.2 "valid serial").
    pub last_input_serial: Option<u32>,
    /// Singleton owner role (§5.3, `singleton.rs`): the listening socket
    /// and its path, unlinked on clean exit.
    pub singleton_owner: Option<singleton::Owner>,
    /// Session-bus name registration (T3.4, ADR 0007): owned for the run,
    /// released best-effort on clean exit; `None` while not yet attempted.
    pub dbus_name: Option<crate::dbus_name::Registration>,
    /// Application-side D-Bus activation in flight (T3.6, ADR 0008): one
    /// worker-thread call polled each tick, parked ActivationState-style.
    pub dbus_activation: Option<crate::dbus_activation::Job>,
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
        mode: SurfaceMode,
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

        let created = compositor.create_surface(qh);
        let shell = match mode {
            SurfaceMode::Overlay => {
                Self::create_layer_surface(globals, qh, &created, width, height)?
            }
            SurfaceMode::Window => Self::create_toplevel(globals, qh, &created, width, height)?,
        };
        let surface = match &shell {
            ShellSurface::Layer(layer) => layer.wl_surface().clone(),
            ShellSurface::Window(window) => window.wl_surface().clone(),
        };

        let pool = RawPool::new(64 * 1024, &shm_state).map_err(|e| format!("wl_shm pool: {e}"))?;
        let activation = ActivationState::bind(globals, qh);

        Ok(Self {
            conn,
            registry,
            output_state,
            seat_state,
            shm: shm_state,
            compositor,
            surface,
            shell,
            pool,
            slots: Vec::new(),
            attached: usize::MAX,
            size: (width, height),
            pending_size: None,
            closed: false,
            quit: None,
            keyboard: None,
            keyboard_focus: false,
            had_keyboard_focus: false,
            session: UiSession::default(),
            key_queue: Vec::new(),
            ui_hub,
            rows,
            reaper: Reaper::default(),
            window,
            qh: qh.clone(),
            ui: slint::Weak::default(),
            first_frame: None,
            activation,
            seat: None,
            last_input_serial: None,
            singleton_owner: None,
            dbus_name: None,
            dbus_activation: None,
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

    /// The Overlay popup surface: top-anchored with a margin, centered
    /// horizontally by the compositor, exclusive keyboard interactivity,
    /// no reserved zone. The output stays compositor-chosen (sway maps it
    /// on the seat-focused output; ADR 0005 records the multi-output rule).
    fn create_layer_surface(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        width: u32,
        height: u32,
    ) -> Result<ShellSurface, String> {
        let layer_shell =
            LayerShell::bind(globals, qh).map_err(|e| format!("no zwlr_layer_shell_v1: {e}"))?;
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
        Ok(ShellSurface::Layer(layer))
    }

    /// The --mode window surface: an xdg-shell toplevel without
    /// decorations (no server-side title bar requested, none drawn --
    /// ADR 0005). The min size keeps the compositor from shrinking the
    /// popup below the design size.
    fn create_toplevel(
        globals: &GlobalList,
        qh: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        width: u32,
        height: u32,
    ) -> Result<ShellSurface, String> {
        let xdg_shell = XdgShell::bind(globals, qh).map_err(|e| format!("no xdg_wm_base: {e}"))?;
        let window = xdg_shell.create_window(surface.clone(), WindowDecorations::ClientOnly, qh);
        window.set_title("Applications");
        window.set_app_id("m0-launcher");
        window.set_min_size(Some((width, height)));
        window.commit();
        Ok(ShellSurface::Window(window))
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
        // Floating toplevels are told to pick their own size (a None axis);
        // keep the design size in that case, like the layer configure.
        let width = configure.new_size.0.map(|w| w.get()).unwrap_or(self.size.0);
        let height = configure.new_size.1.map(|h| h.get()).unwrap_or(self.size.1);
        self.pending_size = Some((width, height));
    }
}

delegate_registry!(App);
delegate_compositor!(App);
delegate_output!(App);
delegate_shm!(App);
delegate_layer!(App);
delegate_seat!(App);
delegate_keyboard!(App);
delegate_xdg_shell!(App);
delegate_xdg_window!(App);
