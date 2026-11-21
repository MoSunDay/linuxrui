//! m0-panel: the T2.2 layer-shell top bar (XFCE-referenced chrome).
//!
//! Connects to the compositor from the environment, anchors a Top layer
//! surface to the top edge spanning the full width, reserves its exclusive
//! zone, and software-renders the launcher label plus a UTC clock into a
//! wl_shm buffer once per second.

use std::env;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use smithay_client_toolkit::reexports::client::globals::registry_queue_init;
use wayland_client::protocol::wl_shm;
use wayland_client::Connection;

mod render;
mod state;
// T4.1 pure decision layer; the event loop wires it with the
// Notifications service in T4.5 (ADR 0009). Unit-tested standalone.
#[allow(dead_code, reason = "wired into the loop by T4.5 notifications")]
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

use state::{BufferSlot, PanelState};

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Panel height in logical pixels; the width follows the output.
const PANEL_HEIGHT: u32 = 42;
/// Label shown on the left side of the bar.
const LABEL: &str = "M0 PANEL :: HEADLESS-CORE LAUNCHER";
/// Poll cadence of the (event-loop free) dispatch loop.
const TICK: Duration = Duration::from_millis(50);

const HELP_TEXT: &str = "m0-panel - layer-shell top bar for the M0 desktop prototype

Usage: m0-panel

Connects to the Wayland compositor from $WAYLAND_DISPLAY/$XDG_RUNTIME_DIR and
maps a Top layer surface named m0-panel: launcher label on the left, UTC clock
on the right, Xfce-blue accent along the bottom edge.
";

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn main() -> ExitCode {
    if env::args().any(|a| a == "--help" || a == "-h") {
        print!("{HELP_TEXT}");
        return ExitCode::SUCCESS;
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
    let conn = Connection::connect_to_env().map_err(|e| {
        format!("could not connect to a Wayland compositor ({e}); verify $WAYLAND_DISPLAY/$XDG_RUNTIME_DIR")
    })?;
    let (globals, mut event_queue) = registry_queue_init::<PanelState>(&conn)
        .map_err(|e| format!("registry roundtrip failed: {e}"))?;
    let qh = event_queue.handle();

    let mut panel = PanelState::new(&globals, &qh, PANEL_HEIGHT)?;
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
                                chip_x,
                                PANEL_HEIGHT,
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
            let clock = render::clock_text(now);
            let chips = panel.tasklist.chips();
            let tray_menus = sni.tray_with_menus();
            let tray: Vec<String> = tray_menus.iter().map(|(t, _)| t.clone()).collect();
            let mut fetch: Option<(menu_model::MenuAnchor, u32)> = None;
            for s in &samples {
                let (x, y) = (s.x.max(0.0) as u32, s.y.max(0.0) as u32);
                match s.target {
                    state::PointerTarget::Popup => match s.kind {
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
                    &render::menu_paint(p.size.0, p.size.1, menu.items(), menu.hover()),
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
            draw(&conn, &sni, &qh, &mut panel, now)?;
            drawn_second = now;
            panel.dirty = false;
        }
        // A roundtrip per tick: flush + sync + dispatch everything the
        // server sent (configures, buffer releases). The old loop only
        // called dispatch_pending, which never reads the socket, so events
        // starved in the kernel buffer and the bar froze after its first
        // frame (T2.3 probe finding). The sync makes the roundtrip return
        // promptly; the bar's 50ms cadence is unaffected.
        event_queue
            .roundtrip(&mut panel)
            .map_err(|e| format!("roundtrip failed: {e}"))?;
        thread::sleep(TICK);
    }
    Ok(())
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

    let clock = render::clock_text(now);
    let chips = panel.tasklist.chips();
    let tray = sni.tray_chips();
    let pixels = render::paint(w, h, LABEL, &clock, &chips, &tray);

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
