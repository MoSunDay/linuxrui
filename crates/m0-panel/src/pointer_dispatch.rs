//! Interactive pointer & touch event dispatch for the panel bar, tray menu,
//! notification toast, and power dropdown (popover actions live in `popover_actions.rs`).

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use glass_ui::sysinfo;

use crate::apploop::PanelLoop;
use crate::glass_render::{self, BarHit};
use crate::housekeeping::{
    close_popover, close_power_menu, open_popover, open_power_menu, refresh_sys_detail,
};
use crate::menu_model::MenuAnchor;
use crate::notifyd;
use crate::popover_actions;
use crate::popover_worker::SysCmd;
use crate::popovers::PopoverKind;
use crate::power_menu;
use crate::state::{PointerTarget, SampleKind};

/// Linux input event button codes (`linux/input-event-codes.h`).
const BTN_RIGHT: u32 = 273;
const BTN_MIDDLE: u32 = 274;

fn hit_at(zones: &[glass_render::BarZone], x: u32) -> Option<&glass_render::BarZone> {
    zones.iter().find(|z| x >= z.x && x < z.x + z.w)
}

/// Return `Some((x, y))` iff surface-local `(x, y)` lies strictly within `(0..w, 0..h)`.
/// Prevents out-of-bounds coordinates (e.g., Wayfire implicit pointer grabs while dragging
/// below the panel bar) from hovering or activating top-bar items.
fn point_in_size(x: f64, y: f64, size: (u32, u32)) -> Option<(u32, u32)> {
    if !x.is_finite() || !y.is_finite() || size.0 == 0 || size.1 == 0 {
        return None;
    }
    if x < 0.0 || y < 0.0 || x >= size.0 as f64 || y >= size.1 as f64 {
        return None;
    }
    Some((x as u32, y as u32))
}

/// Pure hover transition for the top bar on `Enter` / `Motion`.
/// Returns `(next_hover_x, needs_repaint)`.
fn next_bar_hover(
    zones: &[glass_render::BarZone],
    bar_size: (u32, u32),
    prev_hover_x: Option<u32>,
    x: f64,
    y: f64,
) -> (Option<u32>, bool) {
    let prev_hit = prev_hover_x
        .and_then(|px| hit_at(zones, px))
        .map(|z| &z.hit);
    let next =
        point_in_size(x, y, bar_size).and_then(|(bx, _)| hit_at(zones, bx).map(|z| (bx, &z.hit)));
    let next_hover_x = next.map(|(bx, _)| bx);
    let next_hit = next.map(|(_, h)| h);
    let dirty = prev_hit != next_hit || (prev_hover_x.is_some() && next_hover_x.is_none());
    (next_hover_x, dirty)
}

fn clear_bar_hover(state: &mut PanelLoop) {
    if state.bar_hover_x.take().is_some() {
        state.panel.dirty = true;
    }
}

fn clear_other_hovers(state: &mut PanelLoop, active: PointerTarget) {
    if active != PointerTarget::Bar {
        clear_bar_hover(state);
    }
    if active != PointerTarget::Notify && state.notify_hover.take().is_some() {
        state.notify_popup_dirty = true;
    }
    if active != PointerTarget::Menu && state.menu.hover().is_some() {
        state.menu.hover_at(None);
        state.popup_dirty = true;
    }
    if active != PointerTarget::Power && state.power_hover.take().is_some() {
        state.power_popup_dirty = true;
    }
    if active != PointerTarget::Popover && state.popover_hover.take().is_some() {
        state.popover_dirty = true;
    }
}

/// Process all drained pointer/touch samples for the current housekeeping pass.
pub(crate) fn handle_pointer_samples(state: &mut PanelLoop, now: u64) {
    let samples = state.panel.take_pointer();
    if samples.is_empty() {
        return;
    }
    let tray = state.sni.tray_entries();
    let mut fetch: Option<(MenuAnchor, u32)> = None;
    for s in &samples {
        if matches!(
            s.kind,
            SampleKind::Enter | SampleKind::Motion | SampleKind::Press | SampleKind::Scroll
        ) {
            clear_other_hovers(state, s.target);
        }
        match s.target {
            PointerTarget::Notify => handle_notify_sample(state, s.kind, s.x, s.y),
            PointerTarget::Menu => handle_menu_sample(state, s.kind, s.x, s.y),
            PointerTarget::Power => handle_power_sample(state, s.kind, s.x, s.y),
            PointerTarget::Popover => {
                popover_actions::handle_popover_sample(state, s.kind, s.x, s.y, s.scroll_y, now);
            }
            PointerTarget::Backdrop => {
                if s.kind == SampleKind::Press {
                    state.menu.close();
                    close_power_menu(state);
                    close_popover(state);
                }
            }
            PointerTarget::Bar => {
                handle_bar_sample(
                    state, s.kind, s.x, s.y, s.button, s.scroll_y, now, &tray, &mut fetch,
                );
            }
            PointerTarget::Other => {}
        }
    }
    if let Some((a, x)) = fetch {
        state
            .menu_handle
            .request_fetch(state.menu.generation(), a.clone());
        state.pending = Some((a, x));
    }
}

fn handle_notify_sample(state: &mut PanelLoop, kind: SampleKind, x: f64, y: f64) {
    let in_bounds = state
        .panel
        .notify_popup
        .as_ref()
        .is_some_and(|p| point_in_size(x, y, p.size).is_some());
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            if let Some(v) = &state.notify_view {
                let hover = if in_bounds {
                    glass_render::glass_notify_action_at(
                        &state.fonts,
                        state.runtime.font_scale,
                        v,
                        y,
                    )
                } else {
                    None
                };
                if hover != state.notify_hover {
                    state.notify_hover = hover;
                    state.notify_popup_dirty = true;
                }
            }
        }
        SampleKind::Leave => {
            if state.notify_hover.take().is_some() {
                state.notify_popup_dirty = true;
            }
        }
        SampleKind::Press if in_bounds => {
            state.menu.close();
            close_power_menu(state);
            close_popover(state);
            if let Some(v) = &state.notify_view {
                match glass_render::glass_notify_action_at(
                    &state.fonts,
                    state.runtime.font_scale,
                    v,
                    y,
                )
                .and_then(|row| v.actions.get(row))
                {
                    Some((key, _)) => state.notifyd.request(notifyd::UserAction::Invoke {
                        id: v.id,
                        key: key.clone(),
                    }),
                    None => state
                        .notifyd
                        .request(notifyd::UserAction::Dismiss { id: v.id }),
                }
            }
        }
        _ => {}
    }
}

fn handle_menu_sample(state: &mut PanelLoop, kind: SampleKind, x: f64, y: f64) {
    let in_bounds = state
        .panel
        .popup
        .as_ref()
        .is_some_and(|p| point_in_size(x, y, p.size).is_some());
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            if state.menu.is_open() {
                let before = state.menu.hover();
                let row = if in_bounds {
                    glass_render::glass_menu_row_at(
                        y,
                        state.menu.items().len(),
                        state.runtime.font_scale,
                    )
                } else {
                    None
                };
                state.menu.hover_at(row);
                if state.menu.hover() != before {
                    state.popup_dirty = true;
                }
            }
        }
        SampleKind::Leave => {
            if state.menu.hover().is_some() {
                state.menu.hover_at(None);
                state.popup_dirty = true;
            }
        }
        SampleKind::Press if state.menu.is_open() && in_bounds => {
            if let Some(row) = glass_render::glass_menu_row_at(
                y,
                state.menu.items().len(),
                state.runtime.font_scale,
            ) {
                if let Some(id) = state.menu.click_row(row) {
                    if let Some(anchor) = state.menu.anchor().cloned() {
                        state.menu_handle.request_activate(anchor, id);
                    }
                    state.menu.close();
                }
            }
        }
        _ => {}
    }
}

fn handle_power_sample(state: &mut PanelLoop, kind: SampleKind, x: f64, y: f64) {
    let in_bounds = state
        .panel
        .power_popup
        .as_ref()
        .is_some_and(|p| point_in_size(x, y, p.size).is_some());
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            let hover = if in_bounds {
                power_menu::row_at_for(y, state.runtime.font_scale)
            } else {
                None
            };
            if hover != state.power_hover {
                state.power_hover = hover;
                state.power_popup_dirty = true;
            }
        }
        SampleKind::Leave => {
            if state.power_hover.take().is_some() {
                state.power_popup_dirty = true;
            }
        }
        SampleKind::Press if in_bounds => {
            if let Some(row) = power_menu::row_at_for(y, state.runtime.font_scale) {
                if let Some(item) = power_menu::POWER_ITEMS.get(row) {
                    close_power_menu(state);
                    power_menu::execute(item.action);
                }
            } else {
                close_power_menu(state);
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_bar_sample(
    state: &mut PanelLoop,
    kind: SampleKind,
    raw_x: f64,
    raw_y: f64,
    button: u32,
    scroll_y: f64,
    now: u64,
    tray: &[crate::sni::TrayEntry],
    fetch: &mut Option<(MenuAnchor, u32)>,
) {
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            let (next_hover_x, dirty) = next_bar_hover(
                &state.bar_zones,
                state.panel.size,
                state.bar_hover_x,
                raw_x,
                raw_y,
            );
            state.bar_hover_x = next_hover_x;
            if dirty {
                state.panel.dirty = true;
            }
        }
        SampleKind::Leave => {
            clear_bar_hover(state);
        }
        SampleKind::Scroll => {
            let Some((x, _)) = point_in_size(raw_x, raw_y, state.panel.size) else {
                clear_bar_hover(state);
                return;
            };
            if let Some(zone) = hit_at(&state.bar_zones, x) {
                match zone.hit {
                    BarHit::Volume => {
                        let delta = if scroll_y < 0.0 { 5 } else { -5 };
                        state.sys_worker.send(SysCmd::StepVolume(delta));
                    }
                    BarHit::Brightness => {
                        let delta = if scroll_y < 0.0 { 5 } else { -5 };
                        state.sys_worker.send(SysCmd::StepBrightness(delta));
                    }
                    _ => {}
                }
            }
        }
        SampleKind::Press => {
            let Some((x, _)) = point_in_size(raw_x, raw_y, state.panel.size) else {
                clear_bar_hover(state);
                return;
            };
            let hit = hit_at(&state.bar_zones, x).map(|z| z.hit.clone());
            if !matches!(hit, Some(BarHit::Launcher)) {
                dismiss_running_launcher();
            }
            match hit {
                Some(BarHit::Launcher) => {
                    state.menu.close();
                    close_power_menu(state);
                    close_popover(state);
                    power_menu::spawn_detached(
                        "m0-launcher",
                        &["--toggle", "--close-on-focus-loss"],
                    );
                }
                Some(BarHit::Task { id }) => {
                    state.menu.close();
                    close_power_menu(state);
                    close_popover(state);
                    if let Some(seat) = state.panel.seat.as_ref() {
                        state.panel.tasklist.click_window(id, seat);
                        let _ = state.conn.flush();
                    }
                }
                Some(BarHit::Tray { index, x: chip_x }) => {
                    close_power_menu(state);
                    close_popover(state);
                    if let Some(entry) = tray.get(index) {
                        if button == BTN_MIDDLE {
                            state.menu.close();
                            state.sni.request_secondary_activate(
                                entry.bus_name.clone(),
                                entry.path.clone(),
                                chip_x as i32,
                                state.runtime.bar_height as i32,
                            );
                        } else if button == BTN_RIGHT || entry.item_is_menu {
                            match entry.menu.clone() {
                                Some(a)
                                    if !state.menu.is_open() || state.menu.anchor() != Some(&a) =>
                                {
                                    state.menu.begin_open();
                                    *fetch = Some((a, chip_x));
                                }
                                Some(_) | None => state.menu.close(),
                            }
                        } else {
                            // Left-click on SNI item (CopyQ, WeChat, Fcitx5): Activate(x, y)
                            // with automatic DBusMenu fallback if Activate errors.
                            state.menu.close();
                            if state.sni.clear_attention(&entry.bus_name, &entry.path) {
                                state.panel.dirty = true;
                            }
                            let fb = entry.menu.clone().map(|a| (a, chip_x));
                            state.sni.request_activate(
                                entry.bus_name.clone(),
                                entry.path.clone(),
                                chip_x as i32,
                                state.runtime.bar_height as i32,
                                fb,
                            );
                        }
                    } else {
                        state.menu.close();
                    }
                }
                Some(BarHit::SysLoad) => {
                    state.menu.close();
                    close_power_menu(state);
                    if matches!(state.popover, Some(PopoverKind::SysLoad)) {
                        close_popover(state);
                    } else {
                        refresh_sys_detail(state);
                        open_popover(state, PopoverKind::SysLoad);
                    }
                }
                Some(BarHit::Volume) => {
                    state.menu.close();
                    close_power_menu(state);
                    if button == BTN_RIGHT {
                        state.sys_worker.send(SysCmd::ToggleMute);
                    } else if matches!(state.popover, Some(PopoverKind::Volume)) {
                        close_popover(state);
                    } else {
                        open_popover(state, PopoverKind::Volume);
                        state.sys_worker.send(SysCmd::RefreshAudio);
                    }
                }
                Some(BarHit::Network) => {
                    state.menu.close();
                    close_power_menu(state);
                    if matches!(state.popover, Some(PopoverKind::Network)) {
                        close_popover(state);
                    } else {
                        state.net_detail.status = sysinfo::read_network();
                        open_popover(state, PopoverKind::Network);
                        state.sys_worker.send(SysCmd::RefreshNet { rescan: false });
                    }
                }
                Some(BarHit::Brightness) => {
                    state.menu.close();
                    close_power_menu(state);
                    if matches!(state.popover, Some(PopoverKind::Brightness)) {
                        close_popover(state);
                    } else {
                        state.sys.brightness = sysinfo::read_brightness();
                        open_popover(state, PopoverKind::Brightness);
                    }
                }
                Some(BarHit::Battery) => {
                    state.menu.close();
                    close_power_menu(state);
                    if matches!(state.popover, Some(PopoverKind::Battery)) {
                        close_popover(state);
                    } else {
                        let detail = sysinfo::read_battery_detail();
                        state.sys.battery = detail.as_ref().map(|d| d.status);
                        state.battery_detail = detail;
                        open_popover(state, PopoverKind::Battery);
                    }
                }
                Some(BarHit::NotifyBell) => {
                    state.menu.close();
                    close_power_menu(state);
                    if button == BTN_RIGHT {
                        popover_actions::toggle_dnd_and_persist(state);
                    } else if matches!(state.popover, Some(PopoverKind::NotifyCenter)) {
                        close_popover(state);
                    } else {
                        state.notifyd.mark_read();
                        state.notify_badge_key = (state.notifyd.unread(), state.notifyd.dnd());
                        state.panel.dirty = true;
                        open_popover(state, PopoverKind::NotifyCenter);
                    }
                }
                Some(BarHit::Clock) => {
                    state.menu.close();
                    close_power_menu(state);
                    if matches!(state.popover, Some(PopoverKind::Calendar { .. })) {
                        close_popover(state);
                    } else {
                        let today =
                            glass_ui::time::current_date_parts(now, &state.runtime.timezone);
                        open_popover(
                            state,
                            PopoverKind::Calendar {
                                year: today.year,
                                month: today.month,
                            },
                        );
                    }
                }
                Some(BarHit::Power) => {
                    state.menu.close();
                    close_popover(state);
                    if state.power_open {
                        close_power_menu(state);
                    } else {
                        open_power_menu(state);
                    }
                }
                None => {
                    state.menu.close();
                    close_power_menu(state);
                    close_popover(state);
                }
            }
        }
        _ => {}
    }
}

fn launcher_socket_path(runtime_dir: Option<PathBuf>, display: Option<&str>) -> Option<PathBuf> {
    let display = display.filter(|d| !d.is_empty())?;
    let key: String = display
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut path = runtime_dir?;
    path.push(format!("m0-launcher-{key}.sock"));
    Some(path)
}

/// Send a toggle dismissal to an active launcher socket if one listens at `path`.
fn send_launcher_toggle(path: &std::path::Path) -> bool {
    if let Ok(mut stream) = UnixStream::connect(path) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
        if stream.write_all(b"m0-toggle-1\ttoggle\t-\n").is_ok() {
            let _ = stream.shutdown(std::net::Shutdown::Write);
            return true;
        }
    }
    false
}

/// Best-effort close of a running `m0-launcher` via its per-session singleton
/// socket when the user clicks elsewhere on the panel bar.
fn dismiss_running_launcher() {
    let Some(path) = launcher_socket_path(
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from),
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
    ) else {
        return;
    };
    let _ = send_launcher_toggle(&path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::net::UnixListener;

    #[test]
    fn launcher_socket_path_matches_launcher_convention() {
        let dir = PathBuf::from("/run/user/1000");
        assert_eq!(
            launcher_socket_path(Some(dir.clone()), Some("wayland-1")),
            Some(PathBuf::from("/run/user/1000/m0-launcher-wayland-1.sock"))
        );
        assert_eq!(
            launcher_socket_path(Some(dir.clone()), Some("a/b c")),
            Some(PathBuf::from("/run/user/1000/m0-launcher-a_b_c.sock"))
        );
        assert_eq!(launcher_socket_path(Some(dir), Some("")), None);
        assert_eq!(launcher_socket_path(None, Some("wayland-1")), None);
    }

    #[test]
    fn point_in_size_rejects_outside_and_non_finite_coordinates() {
        assert_eq!(point_in_size(0.0, 0.0, (1920, 42)), Some((0, 0)));
        assert_eq!(point_in_size(1919.9, 41.9, (1920, 42)), Some((1919, 41)));
        assert_eq!(point_in_size(-0.1, 20.0, (1920, 42)), None);
        assert_eq!(point_in_size(50.0, -1.0, (1920, 42)), None);
        assert_eq!(point_in_size(1920.0, 20.0, (1920, 42)), None);
        assert_eq!(point_in_size(50.0, 42.0, (1920, 42)), None);
        assert_eq!(point_in_size(900.0, 200.0, (1920, 42)), None);
        assert_eq!(point_in_size(f64::NAN, 10.0, (1920, 42)), None);
        assert_eq!(point_in_size(10.0, f64::INFINITY, (1920, 42)), None);
        assert_eq!(point_in_size(10.0, 10.0, (0, 42)), None);
    }

    #[test]
    fn next_bar_hover_clears_when_pointer_moves_below_bar_or_stale_gap() {
        let zones = vec![
            glass_render::BarZone {
                x: 10,
                w: 80,
                hit: BarHit::Launcher,
            },
            glass_render::BarZone {
                x: 1700,
                w: 160,
                hit: BarHit::Clock,
            },
        ];
        let bar_size = (1920, 42);

        // Enter Launcher pill -> lights up and marks dirty.
        assert_eq!(
            next_bar_hover(&zones, bar_size, None, 45.0, 20.0),
            (Some(45), true)
        );
        // Move within the same pill -> updates hover x without redundant repaint.
        assert_eq!(
            next_bar_hover(&zones, bar_size, Some(45), 60.0, 20.0),
            (Some(60), false)
        );
        // Implicit grab drags below the bar (y=200) -> immediately clears hover.
        assert_eq!(
            next_bar_hover(&zones, bar_size, Some(60), 60.0, 200.0),
            (None, true)
        );
        // Continued motion below the bar over Clock's X coordinate stays unhovered.
        assert_eq!(
            next_bar_hover(&zones, bar_size, None, 1750.0, 200.0),
            (None, false)
        );
        // Stale prev_hover_x in a gap (e.g., after zones shifted) is cleared on gap motion.
        assert_eq!(
            next_bar_hover(&zones, bar_size, Some(500), 520.0, 20.0),
            (None, true)
        );
    }

    #[test]
    fn send_launcher_toggle_writes_toggle_line_when_listener_is_present() {
        let dir =
            std::env::temp_dir().join(format!("m0-panel-dismiss-launcher-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let sock = dir.join("m0-launcher-wayland-0.sock");
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).unwrap();
        assert!(send_launcher_toggle(&sock));
        let (mut stream, _) = listener.accept().unwrap();
        let mut msg = String::new();
        stream.read_to_string(&mut msg).unwrap();
        assert_eq!(msg, "m0-toggle-1\ttoggle\t-\n");
        drop(listener);
        let _ = std::fs::remove_file(&sock);
        let _ = std::fs::remove_dir(&dir);
        assert!(!send_launcher_toggle(&sock));
    }
}
