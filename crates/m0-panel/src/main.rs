//! m0-panel: the T2.2 layer-shell top bar (XFCE-referenced chrome).
//!
//! Connects to the compositor from the environment, anchors a Top layer
//! surface to the top edge spanning the full width, reserves its exclusive
//! zone, and software-renders the launcher label plus a clock (UTC; 12/24h
//! format from `clock.hour12`, schema v2) into a wl_shm buffer once per
//! second.

use std::env;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use wayland_client::protocol::wl_shm;
use wayland_client::Connection;

mod backdrop;
mod glass_popups;
mod glass_render;
mod pointer_dispatch;
mod popover_actions;
mod popover_worker;
mod popovers;
mod power_menu;
#[allow(dead_code, reason = "legacy bitmap render kept for unit test parity")]
mod render;
mod state;
mod theme;
// T6.5 idle fix: the calloop event loop, one housekeeping pass per
// wakeup, and the cross-thread wake socket the workers signal through.
mod apploop;
mod housekeeping;
mod housekeeping_popups;
mod hw_watch;
mod wake;
// T5.5 apply loop (ADR 0011): startup load + inotify self-reload; the
// runtime struct carries everything derived from the config.
mod reload;
// T5.1 theme tokens: the config-driven palette every paint path draws
// with (dark default; light flips bg/ink for the audits to see).
// T4.1 pure decision layer, wired into the loop by T4.5 notifications
// (ADR 0009): the grace/exit tokens below are its log surface.
mod lifecycle;
// T4.2: wlr-foreign-toplevel tasklist (model + protocol adapter).
mod tasklist;
mod xconsoler_ipc;
#[cfg(test)]
mod xconsoler_ipc_tests;
// T4.3: SNI Watcher+Host — pure model + session-bus glue + live signal sync.
mod sni;
mod sni_attention;
mod sni_icon;
mod sni_model;
mod sni_props;
mod sni_sync;

// D1 route A: the tokio runtime that drives every zbus connection.
mod dbus_rt;
// T4.4: minimal DBusMenu client subset — pure popup model + bus glue,
// plus the layer-shell popup surface the open menu maps.
mod dbusmenu;
mod menu_model;
mod popup;
// T4.5: Notifications service — pure bounded store, bus glue, the
// interface implementation and desktop-entry action activation.
mod notify_launch;
mod notify_model;
mod notifyd;
mod notifyd_iface;

use state::{BufferSlot, PanelState};

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;

static POWER_SIGNAL_PENDING: AtomicBool = AtomicBool::new(false);
static SYSLOAD_SIGNAL_PENDING: AtomicBool = AtomicBool::new(false);
static SIGNAL_WAKE_FD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn handle_sigusr1(_sig: libc::c_int) {
    SYSLOAD_SIGNAL_PENDING.store(true, Ordering::SeqCst);
    let fd = SIGNAL_WAKE_FD.load(Ordering::Acquire);
    if fd >= 0 {
        let byte: u8 = 1;
        // SAFETY: `write(2)` on a non-blocking socketpair fd is async-signal-safe.
        unsafe {
            let _ = libc::write(fd, (&byte as *const u8).cast(), 1);
        }
    }
}

extern "C" fn handle_sigusr2(_sig: libc::c_int) {
    POWER_SIGNAL_PENDING.store(true, Ordering::SeqCst);
    let fd = SIGNAL_WAKE_FD.load(Ordering::Acquire);
    if fd >= 0 {
        let byte: u8 = 1;
        // SAFETY: `write(2)` on a non-blocking socketpair fd is async-signal-safe.
        unsafe {
            let _ = libc::write(fd, (&byte as *const u8).cast(), 1);
        }
    }
}

fn install_signals(wake_fd: i32) {
    SIGNAL_WAKE_FD.store(wake_fd, Ordering::Release);
    // SAFETY: async-signal-safe handlers writing only an atomic bool and 1 byte to a non-blocking fd.
    // Note: intentionally do NOT ignore SIGCHLD (SIG_IGN/SA_NOCLDWAIT breaks Command::output() with ECHILD);
    // detached children are double-forked in `power_menu::spawn_detached` so zero zombies occur.
    unsafe {
        let mut sa_usr1: libc::sigaction = std::mem::zeroed();
        sa_usr1.sa_sigaction = handle_sigusr1 as *const () as usize;
        sa_usr1.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa_usr1.sa_mask);
        libc::sigaction(libc::SIGUSR1, &sa_usr1, std::ptr::null_mut());

        let mut sa_usr2: libc::sigaction = std::mem::zeroed();
        sa_usr2.sa_sigaction = handle_sigusr2 as *const () as usize;
        sa_usr2.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa_usr2.sa_mask);
        libc::sigaction(libc::SIGUSR2, &sa_usr2, std::ptr::null_mut());
    }
}

pub(crate) fn take_power_signal() -> bool {
    POWER_SIGNAL_PENDING.swap(false, Ordering::SeqCst)
}

pub(crate) fn take_sysload_signal() -> bool {
    SYSLOAD_SIGNAL_PENDING.swap(false, Ordering::SeqCst)
}

/// Panel height in logical pixels; the width follows the output.
/// Documentation/fallback only since T5.1 — a loaded config file's
/// `panel.height_px` wins (scripts/m2-harness extracts this constant for
/// audit geometry, so it stays at the shipped default).
const PANEL_HEIGHT: u32 = 42;
const HELP_TEXT: &str = "m0-panel - frosted-glass Wayland desktop panel (layer-shell)

Usage: m0-panel [--notify-only]

Connects to the Wayland compositor from $WAYLAND_DISPLAY/$XDG_RUNTIME_DIR and
maps an Argb8888 frosted-glass Top/Bottom layer surface with Apps launcher
button, interactive CJK tasklist, SNI tray + DBusMenu, audio/network/battery
indicators, local timezone clock, session/power menu, and org.freedesktop.Notifications.

--notify-only  serve Notifications without a compositor connection and
               grace-exit once the queue is empty (ADR 0009); without a
               compositor the panel degrades to this mode on its own.
";

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn main() -> ExitCode {
    let mut notify_only = false;
    for a in env::args().skip(1) {
        match a.as_str() {
            "--help" | "-h" => {
                print!("{HELP_TEXT}");
                return ExitCode::SUCCESS;
            }
            "--notify-only" => notify_only = true,
            other => {
                eprintln!("m0-panel: unexpected argument '{other}'; try --help");
                return ExitCode::FAILURE;
            }
        }
    }
    if notify_only {
        return match run_notify_only() {
            Ok(()) => ExitCode::SUCCESS,
            Err(msg) => {
                eprintln!("m0-panel: {msg}");
                ExitCode::FAILURE
            }
        };
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("m0-panel: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    // ADR 0009 #4: the single entry picks its mode from compositor
    // reachability — bus activation without a seat degrades to
    // notify-only instead of refusing service.
    let reachable = Connection::connect_to_env().ok();
    let mode = lifecycle::mode_for_start(reachable.is_some());
    let conn = match (mode, reachable) {
        (lifecycle::Mode::Panel, Some(conn)) => conn,
        (lifecycle::Mode::NotifyOnly, _) => return run_notify_only(),
        (lifecycle::Mode::Panel, None) => return run_notify_only(),
    };
    let (globals, mut event_queue) = registry_queue_init::<PanelState>(&conn)
        .map_err(|e| format!("registry roundtrip failed: {e}"))?;
    let qh = event_queue.handle();

    // T5.1/T5.5 runtime config: one load at startup (log-stable CONFIG_*
    // tokens, defaults on any failure), then a live self-reload loop via
    // inotify (ADR 0011) — the panel must always draw, never crash on a
    // bad file and never log raw file content.
    let (cfg, cfg_from_file) = reload::load_config();
    let initial_dnd = cfg.notification.dnd;
    let (runtime, startup_tokens) = reload::PanelRuntime::new(cfg, cfg_from_file, PANEL_HEIGHT);
    for token in startup_tokens {
        eprintln!("m0-panel: {token}");
    }
    let watch = reload::watch_startup();

    let mut panel = PanelState::new(&globals, &qh, runtime.bar_height, runtime.anchor)?;
    conn.flush()
        .map_err(|e| format!("initial flush failed: {e}"))?;

    // Block until the first configure arrives so the panel knows its width.
    event_queue
        .blocking_dispatch(&mut panel)
        .map_err(|e| format!("dispatch failed while waiting for configure: {e}"))?;

    // T6.5 (plan §9.2 idle): workers publish first, then wake the loop
    // through one socketpair — no polling anywhere on the panel path.
    let (wake, wake_rx) = wake::pair().map_err(|e| format!("wake socket: {e}"))?;
    install_signals(wake.raw_fd());
    let sni = sni::spawn(wake.clone());
    let menu_handle = dbusmenu::spawn(wake.clone());
    let sys_worker = popover_worker::spawn(wake.clone());
    let notifyd = notifyd::spawn(wake, initial_dnd);

    let (fonts, _font_paths) =
        glass_ui::fonts::load_fonts_for_pair(&runtime.font_family, &runtime.font_cjk_family);
    let icons = glass_ui::icons::IconCache::new(&runtime.icon_theme);
    let cpu_prev = glass_ui::sysinfo::read_cpu_snapshot();
    // Skip blocking wpctl/pactl and ACPI EC battery scans before frame 1; fetch async.
    let sys = glass_ui::sysinfo::SysStatus {
        net: glass_ui::sysinfo::read_network(),
        battery: None,
        volume: None,
        load: None,
        brightness: glass_ui::sysinfo::read_brightness(),
    };
    sys_worker.request_volume_refresh();
    sys_worker.request_battery_refresh();
    let battery_detail = None;
    let zh = power_menu::prefer_zh();

    let mut state = apploop::PanelLoop {
        conn: conn.clone(),
        qh,
        panel,
        runtime,
        watch,
        sni,
        menu_handle,
        sys_worker,
        audio_watch: hw_watch::AudioWatchState::default(),
        menu: menu_model::MenuModel::default(),
        pending: None,
        popup_dirty: false,
        notifyd,
        notify_view: None,
        notify_hover: None,
        notify_popup_dirty: false,
        power_open: false,
        power_hover: None,
        power_popup_dirty: false,
        popover: None,
        popover_hover: None,
        popover_dirty: false,
        sys_detail: glass_ui::sysinfo_extra::SysLoadDetail::default(),
        battery_detail,
        audio_sinks: Vec::new(),
        net_detail: glass_ui::sysinfo_extra::NetDetail::default(),
        notify_badge_key: (0, initial_dnd),
        bar_hover_x: None,
        bar_zones: Vec::new(),
        launcher_state: xconsoler_ipc::LauncherState::default(),
        fonts,
        icons,
        sys,
        cpu_prev,
        net_prev: Some(glass_ui::sysinfo_extra::read_net_snapshot(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        )),
        net_selected_iface: glass_ui::sysinfo_extra::load_selected_iface(),
        last_sys_poll: std::time::Instant::now(),
        last_sys_detail_poll: std::time::Instant::now(),
        has_backlight_watch: false,
        zh,
        phase: lifecycle::Phase::Panel,
        last_busy: false,
        lifecycle_now: std::time::Instant::now(),
        drawn_clock: String::new(),
        tray_blink_on: true,
        last_tray_blink: std::time::Instant::now(),
        quit: None,
    };
    let loop_res = apploop::run(&mut state, event_queue, wake_rx);
    SIGNAL_WAKE_FD.store(-1, Ordering::Release);
    loop_res?;

    // The compositor closed the bar (or the session ended): an external
    // shutdown of this instance — the supervisor may restart it through
    // the same single entry with the bounded backoff.
    let t = lifecycle::step(state.phase, lifecycle::Event::ShutdownRequested);
    for eff in &t.effects {
        eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
    }
    Ok(())
}

/// Notify-only mode (ADR 0009 #4): no compositor, one Notifications
/// worker, the same lifecycle step() and tokens. Queue empty + no
/// pending action → grace window → exit; a request during the window
/// revokes it; disconnect outranks everything.
fn run_notify_only() -> Result<(), String> {
    eprintln!("m0-panel: PANEL_MODE mode=notify-only reason=no-compositor");
    let (wake, wake_rx) = wake::pair().map_err(|e| format!("wake socket: {e}"))?;
    let initial_dnd = config_core::io::default_path()
        .and_then(|p| config_core::io::load(&p).ok())
        .map(|c| c.notification.dnd)
        .unwrap_or(false);
    let notifyd = notifyd::spawn(wake, initial_dnd);
    let mut phase = lifecycle::Phase::Serving;
    // Seeded busy so the first idle observation emits WorkDrained: a
    // notify-only start that never owns the name (or never serves a
    // notification) still runs the grace clock and exits instead of
    // idling forever (ADR 0009: bus-activated daemon exits when idle).
    let mut last_busy = true;
    let mut last = std::time::Instant::now();
    loop {
        for line in notifyd.drain_log() {
            eprintln!("m0-panel: {line}");
        }
        let busy = notifyd.busy();
        let dt = last.elapsed();
        last = std::time::Instant::now();
        let mut events = vec![lifecycle::Event::Tick(dt)];
        if busy != last_busy {
            last_busy = busy;
            events.push(if busy {
                lifecycle::Event::WorkArrived
            } else {
                lifecycle::Event::WorkDrained
            });
        }
        for ev in events {
            let t = lifecycle::step(phase, ev);
            for eff in &t.effects {
                // Exit is announced once, by the Exited branch below.
                if !matches!(eff, lifecycle::Effect::Exit(_)) {
                    eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
                }
            }
            phase = t.phase;
        }
        if notifyd.take_bus_lost() {
            let t = lifecycle::step(phase, lifecycle::Event::Disconnected);
            for eff in &t.effects {
                eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
            }
            return Ok(());
        }
        if let lifecycle::Phase::Exited(reason) = phase {
            eprintln!("m0-panel: LIFECYCLE exit={}", reason.token());
            return Ok(());
        }
        // T6.5: block on the worker wake socket instead of a 50 ms poll;
        // the only deadline is the grace countdown, advanced in TICK_MAX
        // chunks so the lifecycle clamp keeps its suspend safety.
        let timeout = match phase {
            lifecycle::Phase::Grace(idle) => Some(
                lifecycle::GRACE_PERIOD
                    .saturating_sub(idle)
                    .min(lifecycle::TICK_MAX),
            ),
            _ => None,
        };
        wake_rx.wait(timeout);
    }
}

/// Pure redraw gate: something must be due (dirty state or a clock flip)
/// *and* the compositor must have released the previous buffer.
pub(crate) fn redraw_due(dirty: bool, second_changed: bool, buffer_free: bool) -> bool {
    buffer_free && (dirty || second_changed)
}

/// True when some slot other than the attached one has been released: the
/// next commit can use it, which in turn releases the attached one.
pub(crate) fn has_free_slot(panel: &PanelState) -> bool {
    // No buffer yet means the first frame is trivially free; afterwards a
    // slot other than the attached one must have been released (committing
    // it releases the attached one in turn).
    panel.slots.is_empty()
        || (0..panel.slots.len())
            .any(|i| i != panel.attached && panel.slots[i].free.load(Ordering::SeqCst))
}

/// Render one frosted-glass `Argb8888` frame into the shm pool and commit it.
pub(crate) fn draw_glass(
    state: &mut apploop::PanelLoop,
    clock: &str,
) -> Result<Vec<glass_render::BarZone>, String> {
    let (w, h) = state.panel.size;
    let s = state.panel.scale.clamp(1, 4);
    let bw = w * s;
    let bh = h * s;
    let stride = bw as i32 * 4;
    let frame_bytes = (bw * bh * 4) as usize;
    state
        .panel
        .pool
        .resize(frame_bytes * 2)
        .map_err(|e| format!("pool resize failed ({e})"))?;
    if state.panel.slots.is_empty() {
        for slot in 0..2 {
            let free = Arc::new(AtomicBool::new(true));
            let buffer = state.panel.pool.create_buffer(
                (slot * frame_bytes) as i32,
                bw as i32,
                bh as i32,
                stride,
                wl_shm::Format::Argb8888,
                free.clone(),
                &state.qh,
            );
            state.panel.slots.push(BufferSlot { buffer, free });
        }
    }
    let slot = (0..state.panel.slots.len())
        .find(|i| *i != state.panel.attached && state.panel.slots[*i].free.load(Ordering::SeqCst));
    let slot = slot.ok_or("no free shm slot (all buffers busy at compositor)")?;
    state.panel.slots[slot].free.store(false, Ordering::SeqCst);

    let blur_key = (w, h, state.runtime.glass.blur);
    if state.panel.bar_blur_key != Some(blur_key) {
        if state.runtime.glass.blur {
            state.panel.blur.apply(
                state.panel.compositor.wl_compositor(),
                &state.panel.surface,
                w as i32,
                h as i32,
                &mut state.panel.bar_blur,
                &state.qh,
            );
        } else {
            glass_ui::blur::BlurManager::clear(&mut state.panel.bar_blur);
        }
        state.panel.bar_blur_key = Some(blur_key);
    }

    let tasks = state.panel.tasklist.items();
    let tray = state.sni.tray_entries();
    let mmap = state.panel.pool.mmap();
    let dst = &mut mmap[slot * frame_bytes..(slot + 1) * frame_bytes];
    let zones = glass_render::paint_glass_bar_into(
        dst,
        w,
        h,
        s,
        &state.runtime.glass,
        &state.fonts,
        state.runtime.font_scale,
        &mut state.icons,
        &tasks,
        &tray,
        &state.sys,
        clock,
        state.notifyd.unread(),
        state.notifyd.dnd(),
        state.bar_hover_x,
        state.launcher_state.active,
        state.zh,
        state.runtime.popup_above,
        state.tray_blink_on,
    );

    let buffer = state.panel.slots[slot].buffer.clone();
    state.panel.attached = slot;
    state.panel.surface.set_buffer_scale(s as i32);
    state.panel.surface.attach(Some(&buffer), 0, 0);
    state
        .panel
        .surface
        .damage_buffer(0, 0, bw as i32, bh as i32);
    if !state.panel.frame_pending {
        state
            .panel
            .surface
            .frame(&state.qh, state.panel.surface.clone());
        state.panel.frame_pending = true;
    }
    state.panel.needs_configure_commit = false;
    state.panel.surface.commit();
    state
        .conn
        .flush()
        .map_err(|e| format!("flush after commit failed: {e}"))?;
    Ok(zones)
}

#[cfg(test)]
mod tests {
    use super::redraw_due;

    #[test]
    fn gate_requires_a_due_reason_and_a_free_buffer() {
        assert!(!redraw_due(false, false, true));
        assert!(redraw_due(true, false, true));
        assert!(redraw_due(false, true, true));
    }

    #[test]
    fn gate_blocks_dirty_redraws_while_buffer_is_busy() {
        // T2.2 review P0: a configure-flipped dirty flag used to bypass the
        // buffer_free gate and could re-commit a buffer still held by the
        // compositor. The gate must hold even for dirty redraws.
        assert!(!redraw_due(true, false, false));
        assert!(!redraw_due(true, true, false));
        assert!(!redraw_due(false, true, false));
    }
}
