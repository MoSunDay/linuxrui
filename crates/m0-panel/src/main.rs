//! m0-panel: the T2.2 layer-shell top bar (XFCE-referenced chrome).
//!
//! Connects to the compositor from the environment, anchors a Top layer
//! surface to the top edge spanning the full width, reserves its exclusive
//! zone, and software-renders the launcher label plus a clock (UTC; 12/24h
//! format from `clock.hour12`, schema v2) into a wl_shm buffer once per
//! second.

use std::env;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use smithay_client_toolkit::shell::wlr_layer::Anchor;
use wayland_client::protocol::wl_shm;
use wayland_client::Connection;

mod render;
mod state;
mod theme;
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

use config_core::{Config, PanelPosition, ThemePreference};
use theme::Palette;

/// Panel height in logical pixels; the width follows the output.
/// Documentation/fallback only since T5.1 — a loaded config file's
/// `panel.height_px` wins (scripts/m2-harness extracts this constant for
/// audit geometry, so it stays at the shipped default).
const PANEL_HEIGHT: u32 = 42;
/// Label shown on the left side of the bar.
const LABEL: &str = "M0 PANEL :: HEADLESS-CORE LAUNCHER";
/// Poll cadence of the (event-loop free) dispatch loop.
const TICK: Duration = Duration::from_millis(50);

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

fn unix_now() -> u64 {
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

    // T5.1 runtime config: one load at startup, log-stable CONFIG_*
    // tokens, defaults on any failure — the panel must always draw, must
    // never crash on a bad file and never logs raw file content.
    let (cfg, cfg_from_file) = load_config();
    // T5.2 clock settings: hour12 drives the bar clock's format. The
    // timezone name is accepted by the schema but M3 renders system
    // local time only (no tz-database dependency in the milestone);
    // anything beyond the UTC default degrades with one stable token.
    let hour12 = cfg.clock.hour12;
    if !cfg.clock.timezone.is_empty() && cfg.clock.timezone != "UTC" {
        eprintln!("m0-panel: CLOCK_TZ_UTC_ONLY");
    }
    if matches!(
        cfg.panel.position,
        PanelPosition::Left | PanelPosition::Right
    ) {
        // Vertical-only edges are not a bar this milestone: degrade to
        // Top and keep serving (extra line, the CONFIG_LOADED line above
        // still records what the file asked for).
        eprintln!("m0-panel: CONFIG_FALLBACK kind=unsupported_position");
    }
    let anchor = panel_anchor(cfg.panel.position);
    // A loaded (and validated) file's height wins; the shipped constant
    // is the no-file fallback and documentation of the default bar.
    let bar_height = if cfg_from_file {
        cfg.panel.height_px
    } else {
        PANEL_HEIGHT
    };
    let palette = theme::from_preference(cfg.appearance.theme);
    // Menus/notifications drop below a top bar, hang above a bottom bar.
    let popup_above = matches!(cfg.panel.position, PanelPosition::Bottom);

    let mut panel = PanelState::new(&globals, &qh, bar_height, anchor)?;
    conn.flush()
        .map_err(|e| format!("initial flush failed: {e}"))?;

    // Block until the first configure arrives so the panel knows its width.
    event_queue
        .blocking_dispatch(&mut panel)
        .map_err(|e| format!("dispatch failed while waiting for configure: {e}"))?;

    // T4.3: SNI Watcher/Host worker. Never fails the panel; every
    // problem (no bus, watcher taken, item vanished) degrades to an
    // SNI_* log line.
    let sni = sni::spawn();

    // T4.4: DBusMenu worker (session-bus subset; degrades to a log line
    // without a bus) plus the pure popup state machine.
    let menu_handle = dbusmenu::spawn();
    let mut menu = menu_model::MenuModel::default();
    // The (anchor, chip x) of the fetch currently in flight.
    let mut pending: Option<(menu_model::MenuAnchor, u32)> = None;
    let mut popup_dirty = false;

    // T4.5: Notifications worker + lifecycle wiring (ADR 0009 #2/#4).
    // Panel mode is resident: the step() events below keep the same
    // tokens that carry the notify-only grace exit in run_notify_only.
    let notifyd = notifyd::spawn();
    let mut notify_view: Option<Arc<notify_model::NotifyView>> = None;
    let mut notify_hover: Option<usize> = None;
    let mut notify_popup_dirty = false;
    let mut phase = lifecycle::Phase::Panel;
    let mut last_busy = false;
    let mut lifecycle_now = std::time::Instant::now();

    let mut drawn_second = u64::MAX;
    while !panel.closed {
        // Tasklist diagnostics are log-stable tokens (TASKLIST_*); drained
        // once per tick so bursts collapse into ordered lines.
        for line in panel.tasklist.take_log() {
            eprintln!("m0-panel: {line}");
        }
        // SNI diagnostics (SNI_*): same drain-then-log convention.
        for line in sni.drain_log() {
            eprintln!("m0-panel: {line}");
        }
        if sni.take_dirty() {
            panel.dirty = true;
        }
        // T4.4 menu diagnostics (MENU_*): same drain-then-log convention.
        for line in menu_handle.drain_log() {
            eprintln!("m0-panel: {line}");
        }
        // T4.5 notification diagnostics (NOTIFY_*/LIFECYCLE): same
        // drain-then-log convention.
        for line in notifyd.drain_log() {
            eprintln!("m0-panel: {line}");
        }
        // Fetch replies whose generation still matches open the popup at
        // their chip; failures keep the menu closed (worker already
        // logged MENU_OPEN_FAILED).
        while let Some((gen, result)) = menu_handle.take_result() {
            if gen != menu.generation() {
                continue; // stale reply (menu closed or superseded)
            }
            match result {
                Ok(items) => {
                    if let Some((anchor, chip_x)) = pending.take() {
                        if menu.open_menu(gen, anchor, items) {
                            let size = menu_model::menu_size(menu.items());
                            match popup::PopupSurface::new(
                                &panel.compositor,
                                &panel.shell,
                                &panel.shm,
                                &qh,
                                popup::Placement::BelowChip { x: chip_x },
                                bar_height,
                                popup_above,
                                size,
                            ) {
                                Ok(p) => {
                                    panel.popup = Some(p);
                                    popup_dirty = true;
                                }
                                Err(e) => {
                                    eprintln!("m0-panel: MENU_POPUP_FAILED reason={e}");
                                    menu.close();
                                }
                            }
                        }
                    }
                }
                Err(_) => {
                    pending = None;
                    menu.close();
                }
            }
        }
        panel.apply_pending();
        let now = unix_now();
        // Every redraw, dirty or clock-driven, waits for the compositor to
        // release the previous buffer: committing a wl_shm buffer the
        // compositor still scans out would tear the bar.
        // T4.4 pointer interaction: bar chips toggle menus, popup rows
        // hover and activate. Pure decisions live in menu_model/render;
        // this is the event plumbing only.
        let samples = panel.take_pointer();
        if !samples.is_empty() {
            let clock = render::clock_text(now, hour12);
            let chips = panel.tasklist.chips();
            let tray_menus = sni.tray_with_menus();
            let tray: Vec<String> = tray_menus.iter().map(|(t, _)| t.clone()).collect();
            let mut fetch: Option<(menu_model::MenuAnchor, u32)> = None;
            for s in &samples {
                let (x, y) = (s.x.max(0.0) as u32, s.y.max(0.0) as u32);
                match s.target {
                    state::PointerTarget::Notify => match s.kind {
                        state::SampleKind::Enter | state::SampleKind::Motion => {
                            if let Some(v) = &notify_view {
                                let hover = render::notify_action_at(v, s.y);
                                if hover != notify_hover {
                                    notify_hover = hover;
                                    notify_popup_dirty = true;
                                }
                            }
                        }
                        state::SampleKind::Press => {
                            // A press on the popup either invokes an
                            // action row or dismisses; any open tray
                            // menu closes with it.
                            menu.close();
                            if let Some(v) = &notify_view {
                                match render::notify_action_at(v, s.y)
                                    .and_then(|row| v.actions.get(row))
                                {
                                    Some((key, _)) => {
                                        notifyd.request(notifyd::UserAction::Invoke {
                                            id: v.id,
                                            key: key.clone(),
                                        })
                                    }
                                    None => {
                                        notifyd.request(notifyd::UserAction::Dismiss { id: v.id })
                                    }
                                }
                            }
                        }
                        _ => {}
                    },
                    state::PointerTarget::Menu => match s.kind {
                        state::SampleKind::Enter | state::SampleKind::Motion => {
                            if menu.is_open() {
                                let before = menu.hover();
                                menu.hover_at(menu_model::row_at(y));
                                if menu.hover() != before {
                                    popup_dirty = true;
                                }
                            }
                        }
                        state::SampleKind::Press => {
                            if menu.is_open() {
                                if let Some(row) = menu_model::row_at(y) {
                                    if let Some(id) = menu.click_row(row) {
                                        if let Some(anchor) = menu.anchor().cloned() {
                                            menu_handle.request_activate(anchor, id);
                                        }
                                        menu.close();
                                    }
                                }
                            }
                        }
                        _ => {}
                    },
                    state::PointerTarget::Bar if s.kind == state::SampleKind::Press => {
                        match render::tray_chip_at(panel.size.0, LABEL, &clock, &chips, &tray, x) {
                            Some((i, chip_x, _)) => {
                                match tray_menus.get(i).and_then(|(_, a)| a.clone()) {
                                    Some(a) if !menu.is_open() || menu.anchor() != Some(&a) => {
                                        menu.begin_open();
                                        fetch = Some((a, chip_x));
                                    }
                                    // Same chip again or a menu-less chip: shut.
                                    Some(_) | None => menu.close(),
                                }
                            }
                            // Press elsewhere on the bar dismisses.
                            None => menu.close(),
                        }
                    }
                    _ => {}
                }
            }
            if let Some((a, x)) = fetch {
                menu_handle.request_fetch(menu.generation(), a.clone());
                pending = Some((a, x));
            }
        }
        // T4.5 notification popup reconcile: the worker's snapshot
        // drives a Top|RIGHT popup of exactly the view's size; a view
        // change recreates it only when the size changed (no flicker).
        if notifyd.take_dirty() {
            notify_view = if notifyd.serving() {
                notifyd.view()
            } else {
                None // name taken: diagnostics only, never a popup
            };
            match &notify_view {
                Some(v) => {
                    let size = render::notify_size(v);
                    let needs_new = panel
                        .notify_popup
                        .as_ref()
                        .is_none_or(|p| p.closed || p.size != size);
                    if needs_new {
                        if let Some(p) = panel.notify_popup.take() {
                            p.destroy();
                        }
                        match popup::PopupSurface::new(
                            &panel.compositor,
                            &panel.shell,
                            &panel.shm,
                            &qh,
                            popup::Placement::BelowRightEdge,
                            bar_height,
                            popup_above,
                            size,
                        ) {
                            Ok(p) => {
                                panel.notify_popup = Some(p);
                                notify_popup_dirty = true;
                            }
                            Err(e) => {
                                eprintln!("m0-panel: NOTIFY_POPUP_FAILED reason={e}")
                            }
                        }
                    } else {
                        notify_popup_dirty = true;
                    }
                    notify_hover = None;
                }
                None => {
                    if let Some(p) = panel.notify_popup.take() {
                        p.destroy();
                    }
                    notify_popup_dirty = false;
                }
            }
        }
        if panel.notify_popup.as_ref().is_some_and(|p| p.closed) {
            if let Some(p) = panel.notify_popup.take() {
                p.destroy();
            }
            notify_popup_dirty = false;
        }
        if panel
            .notify_popup
            .as_mut()
            .is_some_and(|p| p.apply_pending())
        {
            notify_popup_dirty = true;
        }
        if notify_popup_dirty {
            let painted = panel.notify_popup.as_mut().map(|p| match &notify_view {
                Some(v) => p.draw(
                    &qh,
                    &render::notify_paint(p.size.0, p.size.1, &palette, v, notify_hover),
                ),
                None => Ok(false),
            });
            match painted {
                Some(Ok(true)) => notify_popup_dirty = false,
                Some(Ok(false)) => {} // buffer busy: retry next tick
                Some(Err(e)) => {
                    eprintln!("m0-panel: NOTIFY_POPUP_DRAW_FAILED reason={e}");
                    notify_popup_dirty = false;
                }
                None => notify_popup_dirty = false,
            }
        }
        // T4.5 lifecycle: panel mode absorbs work events (resident); the
        // tokens only ever fire here for disconnect (断连即退出).
        let busy = notifyd.busy();
        let dt = lifecycle_now.elapsed();
        lifecycle_now = std::time::Instant::now();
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
                eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
            }
            phase = t.phase;
        }
        if notifyd.take_bus_lost() {
            let t = lifecycle::step(phase, lifecycle::Event::Disconnected);
            for eff in &t.effects {
                eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
            }
            return Err("session bus lost".to_string());
        }
        if let lifecycle::Phase::Exited(reason) = phase {
            eprintln!("m0-panel: LIFECYCLE exit={}", reason.token());
            return Ok(());
        }
        // A server-closed popup closes the menu; a closed menu unmaps its
        // popup — unless a fetch is still in flight (begin_open keeps
        // the menu "closed" until its reply lands).
        if panel.popup.as_ref().is_some_and(|p| p.closed) {
            menu.close();
        }
        if !menu.is_open() && pending.is_none() {
            if let Some(p) = panel.popup.take() {
                p.destroy();
            }
            popup_dirty = false;
        }
        if let Some(p) = panel.popup.as_mut() {
            if p.apply_pending() {
                popup_dirty = true;
            }
        }
        if popup_dirty {
            match panel.popup.as_mut().map(|p| {
                p.draw(
                    &qh,
                    &render::menu_paint(p.size.0, p.size.1, &palette, menu.items(), menu.hover()),
                )
            }) {
                Some(Ok(true)) => popup_dirty = false,
                Some(Ok(false)) => {} // buffer busy: retry next tick
                Some(Err(e)) => {
                    eprintln!("m0-panel: MENU_POPUP_DRAW_FAILED reason={e}");
                    popup_dirty = false;
                }
                None => popup_dirty = false,
            }
        }
        let second_changed = now != drawn_second;
        let buffer_free = has_free_slot(&panel);
        if redraw_due(panel.dirty, second_changed, buffer_free) && panel.size.0 > 0 {
            draw(&conn, &sni, &qh, &mut panel, &palette, hour12, now)?;
            drawn_second = now;
            panel.dirty = false;
        }
        // A roundtrip per tick: flush + sync + dispatch everything the
        // server sent (configures, buffer releases). The old loop only
        // called dispatch_pending, which never reads the socket, so events
        // starved in the kernel buffer and the bar froze after its first
        // frame (T2.3 probe finding). The sync makes the roundtrip return
        // promptly; the bar's 50ms cadence is unaffected.
        if let Err(e) = event_queue.roundtrip(&mut panel) {
            let t = lifecycle::step(phase, lifecycle::Event::Disconnected);
            for eff in &t.effects {
                eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
            }
            return Err(format!("roundtrip failed: {e}"));
        }
        thread::sleep(TICK);
    }
    // The compositor closed the bar (or the session ended): an external
    // shutdown of this instance — the supervisor may restart it through
    // the same single entry with the bounded backoff.
    let t = lifecycle::step(phase, lifecycle::Event::ShutdownRequested);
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
    let notifyd = notifyd::spawn();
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
        thread::sleep(TICK);
    }
}

/// Resolve the startup config (T5.1): `$M0_CONFIG`, else the XDG
/// location, else none. Exactly one `CONFIG_*` line is logged; any
/// failure degrades to [`Config::default`] so the panel always draws.
/// The bool says whether a real file produced the config (its validated
/// `panel.height_px` then wins over the built-in fallback).
fn load_config() -> (Config, bool) {
    let Some(path) = config_core::io::default_path() else {
        eprintln!("m0-panel: CONFIG_FALLBACK kind=missing");
        return (Config::default(), false);
    };
    if !path.is_file() {
        eprintln!("m0-panel: CONFIG_FALLBACK kind=missing");
        return (Config::default(), false);
    }
    match config_core::io::load(&path) {
        Ok(cfg) => {
            eprintln!(
                "m0-panel: CONFIG_LOADED path={} theme={}",
                path.display(),
                theme_name(cfg.appearance.theme)
            );
            (cfg, true)
        }
        Err(e) => {
            // fallback_kind is a stable tag; the error detail itself
            // never reaches the log (it may quote raw file content).
            eprintln!("m0-panel: CONFIG_FALLBACK kind={}", e.fallback_kind());
            (Config::default(), false)
        }
    }
}

/// Log-safe theme name for the CONFIG_LOADED token.
fn theme_name(theme: ThemePreference) -> &'static str {
    match theme {
        ThemePreference::Light => "light",
        ThemePreference::Dark => "dark",
        ThemePreference::Auto => "auto",
    }
}

/// Vertical layer-shell anchor for the configured position. Left/Right
/// are not bars this milestone; the caller logs the fallback token.
fn panel_anchor(position: PanelPosition) -> Anchor {
    match position {
        PanelPosition::Top => Anchor::TOP,
        PanelPosition::Bottom => Anchor::BOTTOM,
        PanelPosition::Left | PanelPosition::Right => Anchor::TOP,
    }
}

/// Pure redraw gate: something must be due (dirty state or a clock flip)
/// *and* the compositor must have released the previous buffer.
fn redraw_due(dirty: bool, second_changed: bool, buffer_free: bool) -> bool {
    buffer_free && (dirty || second_changed)
}

/// True when some slot other than the attached one has been released: the
/// next commit can use it, which in turn releases the attached one.
fn has_free_slot(panel: &PanelState) -> bool {
    // No buffer yet means the first frame is trivially free; afterwards a
    // slot other than the attached one must have been released (committing
    // it releases the attached one in turn).
    panel.slots.is_empty()
        || (0..panel.slots.len())
            .any(|i| i != panel.attached && panel.slots[i].free.load(Ordering::SeqCst))
}

/// Render one frame into the shm pool and commit it.
fn draw(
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
    use super::{panel_anchor, redraw_due, theme_name};
    use config_core::{PanelPosition, ThemePreference};
    use smithay_client_toolkit::shell::wlr_layer::Anchor;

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

    #[test]
    fn supported_positions_map_to_their_edges() {
        assert_eq!(panel_anchor(PanelPosition::Top), Anchor::TOP);
        assert_eq!(panel_anchor(PanelPosition::Bottom), Anchor::BOTTOM);
        // Unsupported edges degrade to Top (the caller logs the token).
        assert_eq!(panel_anchor(PanelPosition::Left), Anchor::TOP);
        assert_eq!(panel_anchor(PanelPosition::Right), Anchor::TOP);
    }

    #[test]
    fn theme_names_are_stable_tokens() {
        assert_eq!(theme_name(ThemePreference::Light), "light");
        assert_eq!(theme_name(ThemePreference::Dark), "dark");
        assert_eq!(theme_name(ThemePreference::Auto), "auto");
    }
}
