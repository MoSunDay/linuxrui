//! Interactive pointer & touch event dispatch for the panel bar, tray menu,
//! notification toast, and power dropdown (popover actions live in `popover_actions.rs`).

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

/// Process all drained pointer/touch samples for the current housekeeping pass.
pub(crate) fn handle_pointer_samples(state: &mut PanelLoop, now: u64) {
    let samples = state.panel.take_pointer();
    if samples.is_empty() {
        return;
    }
    let tray = state.sni.tray_entries();
    let mut fetch: Option<(MenuAnchor, u32)> = None;
    for s in &samples {
        let x = s.x.max(0.0) as u32;
        match s.target {
            PointerTarget::Notify => handle_notify_sample(state, s.kind, s.y),
            PointerTarget::Menu => handle_menu_sample(state, s.kind, s.y),
            PointerTarget::Power => handle_power_sample(state, s.kind, s.y),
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
                handle_bar_sample(state, s.kind, x, s.button, s.scroll_y, now, &tray, &mut fetch);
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

fn handle_notify_sample(state: &mut PanelLoop, kind: SampleKind, y: f64) {
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            if let Some(v) = &state.notify_view {
                let hover = glass_render::glass_notify_action_at(
                    &state.fonts,
                    state.runtime.font_scale,
                    v,
                    y,
                );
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
        SampleKind::Press => {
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

fn handle_menu_sample(state: &mut PanelLoop, kind: SampleKind, y: f64) {
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            if state.menu.is_open() {
                let before = state.menu.hover();
                let row = glass_render::glass_menu_row_at(
                    y,
                    state.menu.items().len(),
                    state.runtime.font_scale,
                );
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
        SampleKind::Press if state.menu.is_open() => {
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

fn handle_power_sample(state: &mut PanelLoop, kind: SampleKind, y: f64) {
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            let hover = power_menu::row_at_for(y, state.runtime.font_scale);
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
        SampleKind::Press => {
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
    x: u32,
    button: u32,
    scroll_y: f64,
    now: u64,
    tray: &[crate::sni::TrayEntry],
    fetch: &mut Option<(MenuAnchor, u32)>,
) {
    match kind {
        SampleKind::Enter | SampleKind::Motion => {
            let prev_hit = state
                .bar_hover_x
                .and_then(|px| hit_at(&state.bar_zones, px))
                .map(|z| &z.hit);
            let next_hit = hit_at(&state.bar_zones, x).map(|z| &z.hit);
            if prev_hit != next_hit {
                state.bar_hover_x = if next_hit.is_some() { Some(x) } else { None };
                state.panel.dirty = true;
            }
        }
        SampleKind::Leave => {
            if state.bar_hover_x.take().is_some() {
                state.panel.dirty = true;
            }
        }
        SampleKind::Scroll => {
            if let Some(zone) = hit_at(&state.bar_zones, x) {
                match zone.hit {
                    BarHit::Volume => {
                        let delta = if scroll_y < 0.0 { 5 } else { -5 };
                        state.sys_worker.send(SysCmd::StepVolume(delta));
                    }
                    BarHit::Battery => {
                        let delta = if scroll_y < 0.0 { 5 } else { -5 };
                        state.sys_worker.send(SysCmd::StepBrightness(delta));
                    }
                    _ => {}
                }
            }
        }
        SampleKind::Press => {
            let hit = hit_at(&state.bar_zones, x).map(|z| z.hit.clone());
            match hit {
                Some(BarHit::Launcher) => {
                    state.menu.close();
                    close_power_menu(state);
                    close_popover(state);
                    power_menu::spawn_detached("m0-launcher", &["--toggle", "--close-on-focus-loss"]);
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
                                    if !state.menu.is_open()
                                        || state.menu.anchor() != Some(&a) =>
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
                Some(BarHit::Battery) => {
                    state.menu.close();
                    close_power_menu(state);
                    if matches!(state.popover, Some(PopoverKind::Brightness)) {
                        close_popover(state);
                    } else {
                        state.sys.brightness = sysinfo::read_brightness();
                        open_popover(state, PopoverKind::Brightness);
                    }
                }
                Some(BarHit::NotifyBell) => {
                    state.menu.close();
                    close_power_menu(state);
                    if button == BTN_RIGHT {
                        state.notifyd.toggle_dnd();
                        state.notify_badge_key = (state.notifyd.unread(), state.notifyd.dnd());
                        state.panel.dirty = true;
                        if matches!(state.popover, Some(PopoverKind::NotifyCenter)) {
                            state.popover_dirty = true;
                        }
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
