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

mod render;
mod state;
mod theme;
// T6.5 idle fix: the calloop event loop, one housekeeping pass per
// wakeup, and the cross-thread wake socket the workers signal through.
mod apploop;
mod housekeeping;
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
// T4.3: SNI Watcher+Host — pure model + session-bus glue.
mod sni;
mod sni_model;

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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use theme::Palette;

/// Panel height in logical pixels; the width follows the output.
/// Documentation/fallback only since T5.1 — a loaded config file's
/// `panel.height_px` wins (scripts/m2-harness extracts this constant for
/// audit geometry, so it stays at the shipped default).
const PANEL_HEIGHT: u32 = 42;
/// Label shown on the left side of the bar.
const LABEL: &str = "M0 PANEL :: HEADLESS-CORE LAUNCHER";
const HELP_TEXT: &str = "m0-panel - layer-shell top bar for the M0 desktop prototype

Usage: m0-panel [--notify-only]

Connects to the Wayland compositor from $WAYLAND_DISPLAY/$XDG_RUNTIME_DIR and
maps a Top layer surface named m0-panel: launcher label on the left, UTC clock
on the right, Xfce-blue accent along the bottom edge. The process also owns
org.freedesktop.Notifications on the session bus (a taken name degrades to a
diagnostic, never a grab) and shows a bounded notification popup.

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
    let sni = sni::spawn(wake.clone());
    let menu_handle = dbusmenu::spawn(wake.clone());
    let notifyd = notifyd::spawn(wake);

    let mut state = apploop::PanelLoop {
        conn: conn.clone(),
        qh,
        panel,
        runtime,
        watch,
        sni,
        menu_handle,
        menu: menu_model::MenuModel::default(),
        pending: None,
        popup_dirty: false,
        notifyd,
        notify_view: None,
        notify_hover: None,
        notify_popup_dirty: false,
        phase: lifecycle::Phase::Panel,
        last_busy: false,
        lifecycle_now: std::time::Instant::now(),
        drawn_clock: String::new(),
        quit: None,
    };
    apploop::run(&mut state, event_queue, wake_rx)?;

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
    let notifyd = notifyd::spawn(wake);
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

/// Render one frame into the shm pool and commit it.
pub(crate) fn draw(
    conn: &Connection,
    sni: &sni::SniHandle,
    qh: &wayland_client::QueueHandle<PanelState>,
    panel: &mut PanelState,
    palette: &Palette,
    hour12: bool,
    now: u64,
) -> Result<(), String> {
    let (w, h) = panel.size;
    let stride = w as i32 * 4;
    let frame_bytes = (w * h * 4) as usize;
    // Two slots share the pool; the release flow needs the alternation.
    panel
        .pool
        .resize(frame_bytes * 2)
        .map_err(|e| format!("pool resize failed ({e})"))?;
    if panel.slots.is_empty() {
        for slot in 0..2 {
            let free = Arc::new(AtomicBool::new(true));
            let buffer = panel.pool.create_buffer(
                (slot * frame_bytes) as i32,
                w as i32,
                h as i32,
                stride,
                wl_shm::Format::Xrgb8888,
                free.clone(),
                qh,
            );
            panel.slots.push(BufferSlot { buffer, free });
        }
    }
    // A released slot that is not the one still attached: committing it
    // releases the old one and keeps the alternation going.
    let slot = (0..panel.slots.len())
        .find(|i| *i != panel.attached && panel.slots[*i].free.load(Ordering::SeqCst));
    let slot = slot.ok_or("no free shm slot (all buffers busy at compositor)")?;
    panel.slots[slot].free.store(false, Ordering::SeqCst);

    let clock = render::clock_text(now, hour12);
    let chips = panel.tasklist.chips();
    let tray = sni.tray_chips();
    let pixels = render::paint(w, h, palette, LABEL, &clock, &chips, &tray);

    // Copy exactly one frame worth of bytes into this slot's pool range.
    let n = pixels.len().min(frame_bytes);
    panel.pool.mmap()[slot * frame_bytes..slot * frame_bytes + n].copy_from_slice(&pixels[..n]);

    let buffer = panel.slots[slot].buffer.clone();
    panel.attached = slot;
    panel.surface.attach(Some(&buffer), 0, 0);
    panel.surface.damage_buffer(0, 0, w as i32, h as i32);
    panel.surface.commit();
    conn.flush()
        .map_err(|e| format!("flush after commit failed: {e}"))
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
