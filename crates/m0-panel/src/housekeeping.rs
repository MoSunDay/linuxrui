//! Panel housekeeping pass: drains workers, delegates pointer/touch events to
//! `pointer_dispatch`, reconciles floating frosted-glass popups, and renders
//! `Argb8888` frames.

use std::time::{Duration, Instant};

use glass_ui::sysinfo;
use glass_ui::sysinfo_extra;

use crate::apploop::PanelLoop;
use crate::glass_render;
use crate::lifecycle;
use crate::pointer_dispatch;
use crate::popover_worker::SysReply;
use crate::popovers::{self, PopoverKind, PopoverView};
use crate::popup;
use crate::power_menu;

/// Refresh lightweight sysfs/procfs status (CPU / MEM / NET) every 2 seconds.
pub(crate) const SYS_POLL_INTERVAL: Duration = Duration::from_secs(2);
/// Live refresh cadence while the System Monitor popover is open (real-time net speed).
pub(crate) const SYS_DETAIL_LIVE_INTERVAL: Duration = Duration::from_secs(1);

fn monotonic_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sample_bar_net_pct(state: &mut PanelLoop) -> u8 {
    let cur = sysinfo_extra::read_net_snapshot(monotonic_ms());
    let rate =
        sysinfo_extra::compute_net_rate(state.net_prev.as_ref(), &cur, &state.net_selected_iface);
    state.net_prev = Some(cur);
    rate.bar_pct
}

pub(crate) fn refresh_sys_detail(state: &mut PanelLoop) {
    let cpu = state.sys.load.map(|l| l.cpu_pct).unwrap_or(0);
    state.sys_detail = sysinfo_extra::read_sys_load_detail(
        cpu,
        6,
        &mut state.net_prev,
        monotonic_ms(),
        &state.net_selected_iface,
    );
    if let Some(load) = state.sys.load.as_mut() {
        load.net_pct = state.sys_detail.net_bar_pct;
    }
    state.last_sys_detail_poll = Instant::now();
    state.panel.dirty = true;
    state.popover_dirty = true;
}

/// Drain worker state, reconcile popups, paint what is due, feed the
/// lifecycle layer. Returns `Err` on a lost session bus (terminal).
pub(crate) fn housekeeping(state: &mut PanelLoop) -> Result<(), String> {
    for line in state.panel.tasklist.take_log() {
        eprintln!("m0-panel: {line}");
    }
    for line in state.sni.drain_log() {
        eprintln!("m0-panel: {line}");
    }
    // Keep SNI active-window tracking in sync so opening/focusing an app stops blinking.
    let active_wins: Vec<(String, String)> = state
        .panel
        .tasklist
        .items()
        .into_iter()
        .filter(|t| t.activated && !t.minimized)
        .map(|t| (t.app_id, t.title))
        .collect();
    if state.sni.sync_active_windows(active_wins) {
        state.panel.dirty = true;
    }
    for origin in state.notifyd.drain_origins() {
        if state.sni.notify_app_message(
            &origin.app_name,
            &origin.app_icon,
            origin.desktop_entry.as_deref(),
        ) {
            state.tray_blink_on = true;
            state.last_tray_blink = Instant::now();
            state.panel.dirty = true;
        }
    }
    if state.sni.take_dirty() {
        state.panel.dirty = true;
    }
    if state.sni.has_attention_item() {
        if state.last_tray_blink.elapsed() >= Duration::from_millis(500) {
            state.tray_blink_on = !state.tray_blink_on;
            state.last_tray_blink = Instant::now();
            state.panel.dirty = true;
        }
    } else if !state.tray_blink_on {
        state.tray_blink_on = true;
        state.panel.dirty = true;
    }
    if let Some((anchor, chip_x)) = state.sni.take_fallback_menu() {
        state.menu.begin_open();
        state
            .menu_handle
            .request_fetch(state.menu.generation(), anchor.clone());
        state.pending = Some((anchor, chip_x));
    }
    for line in state.menu_handle.drain_log() {
        eprintln!("m0-panel: {line}");
    }
    for line in state.notifyd.drain_log() {
        eprintln!("m0-panel: {line}");
    }

    // Drain async audio / Wi-Fi worker replies.
    for reply in state.sys_worker.drain_replies() {
        match reply {
            SysReply::Volume(volume) => {
                if volume != state.sys.volume {
                    state.sys.volume = volume;
                    state.panel.dirty = true;
                    if matches!(state.popover, Some(PopoverKind::Volume)) {
                        state.popover_dirty = true;
                    }
                }
            }
            SysReply::Audio { volume, sinks } => {
                if volume != state.sys.volume {
                    state.sys.volume = volume;
                    state.panel.dirty = true;
                }
                state.audio_sinks = sinks;
                if matches!(state.popover, Some(PopoverKind::Volume)) {
                    state.popover_dirty = true;
                }
            }
            SysReply::Brightness(br) => {
                if br != state.sys.brightness {
                    state.sys.brightness = br;
                    state.panel.dirty = true;
                }
                if matches!(state.popover, Some(PopoverKind::Brightness)) {
                    state.popover_dirty = true;
                }
            }
            SysReply::Network(detail) => {
                if detail.status != state.sys.net {
                    state.sys.net = detail.status.clone();
                    state.panel.dirty = true;
                }
                state.net_detail = detail;
                if matches!(state.popover, Some(PopoverKind::Network)) {
                    state.popover_dirty = true;
                }
            }
        }
    }

    // SIGUSR1 (Ctrl+Shift+Esc shortcut) toggles native System Monitor popover.
    if crate::take_sysload_signal() {
        state.menu.close();
        close_power_menu(state);
        if matches!(state.popover, Some(PopoverKind::SysLoad)) {
            close_popover(state);
        } else {
            refresh_sys_detail(state);
            open_popover(state, PopoverKind::SysLoad);
        }
    }

    // SIGUSR2 (Ctrl+Alt+Del shortcut) toggles the Session / Power menu.
    if crate::take_power_signal() {
        state.menu.close();
        close_popover(state);
        if state.power_open {
            close_power_menu(state);
        } else {
            open_power_menu(state);
        }
    }

    // Periodic lightweight sysfs/procfs check (CPU / MEM / NET on selected NIC).
    if state.last_sys_poll.elapsed() >= SYS_POLL_INTERVAL {
        let sysload_open = matches!(state.popover, Some(PopoverKind::SysLoad));
        let net_pct = if sysload_open {
            state.sys.load.map(|l| l.net_pct).unwrap_or(0)
        } else {
            sample_bar_net_pct(state)
        };
        let mut load = sysinfo::sample_sys_load(&mut state.cpu_prev);
        if let Some(l) = load.as_mut() {
            l.net_pct = net_pct;
        }
        let next_bat_detail = sysinfo::read_battery_detail();
        let next_sys = sysinfo::SysStatus {
            net: sysinfo::read_network(),
            battery: next_bat_detail.as_ref().map(|d| d.status),
            volume: state.sys.volume,
            load,
            brightness: sysinfo::read_brightness(),
        };
        if next_bat_detail != state.battery_detail {
            state.battery_detail = next_bat_detail;
            if matches!(state.popover, Some(PopoverKind::Battery)) {
                state.popover_dirty = true;
            }
        }
        if next_sys != state.sys {
            let brightness_changed = next_sys.brightness != state.sys.brightness;
            state.sys = next_sys;
            state.panel.dirty = true;
            if brightness_changed && matches!(state.popover, Some(PopoverKind::Brightness)) {
                state.popover_dirty = true;
            }
        }
        if state.audio_watch.disabled && crate::hw_watch::audio_server_present() {
            state.sys_worker.request_volume_refresh();
        }
        state.last_sys_poll = Instant::now();
    }

    // Live 1Hz CPU + RAM + Network throughput updates while System Monitor popover is open.
    if matches!(state.popover, Some(PopoverKind::SysLoad))
        && state.last_sys_detail_poll.elapsed() >= SYS_DETAIL_LIVE_INTERVAL
    {
        state.sys.load = sysinfo::sample_sys_load(&mut state.cpu_prev);
        refresh_sys_detail(state);
        state.panel.dirty = true;
    }

    // Keep Notification Bell badge / DND icon in sync with notifyd state.
    let badge_key = (state.notifyd.unread(), state.notifyd.dnd());
    if badge_key != state.notify_badge_key {
        state.notify_badge_key = badge_key;
        state.panel.dirty = true;
        if matches!(state.popover, Some(PopoverKind::NotifyCenter)) {
            state.popover_dirty = true;
        }
    }

    // Reconcile DBusMenu fetch replies.
    while let Some((gen, result)) = state.menu_handle.take_result() {
        if gen != state.menu.generation() {
            continue;
        }
        match result {
            Ok(items) => {
                if let Some((anchor, chip_x)) = state.pending.take() {
                    if state.menu.open_menu(gen, anchor, items) {
                        close_power_menu(state);
                        close_popover(state);
                        let size = glass_render::glass_menu_size(
                            &state.fonts,
                            state.runtime.font_scale,
                            state.menu.items(),
                        );
                        match popup::PopupSurface::new(
                            &state.panel.compositor,
                            &state.panel.shell,
                            &state.panel.shm,
                            &state.panel.blur,
                            state.runtime.glass.blur,
                            &state.qh,
                            popup::Placement::BelowChip {
                                x: chip_x,
                                bar_width: state.panel.size.0,
                            },
                            state.runtime.bar_height,
                            state.runtime.popup_above,
                            size,
                            state.panel.scale,
                        ) {
                            Ok(p) => {
                                state.panel.popup = Some(p);
                                state.popup_dirty = true;
                            }
                            Err(e) => {
                                eprintln!("m0-panel: MENU_POPUP_FAILED reason={e}");
                                state.menu.close();
                            }
                        }
                    }
                }
            }
            Err(_) => {
                state.pending = None;
                state.menu.close();
            }
        }
    }

    state.panel.apply_pending();
    if state.panel.popup_scale_dirty {
        state.panel.popup_scale_dirty = false;
        if state.panel.popup.is_some() {
            state.popup_dirty = true;
        }
        if state.panel.notify_popup.is_some() {
            state.notify_popup_dirty = true;
        }
        if state.panel.power_popup.is_some() {
            state.power_popup_dirty = true;
        }
        if state.panel.popover_popup.is_some() {
            state.popover_dirty = true;
        }
    }
    let now = crate::unix_now();

    pointer_dispatch::handle_pointer_samples(state, now);
    crate::xconsoler_ipc::reconcile_launcher_state(&mut state.launcher_state, &mut state.panel.dirty);
    reconcile_notify_popup(state);
    reconcile_power_popup(state);
    reconcile_popover_popup(state, now);

    // Lifecycle check.
    if let Some(res) = step_lifecycle(state) {
        return res;
    }

    reconcile_menu_popup(state);
    sync_backdrop(state);

    // Panel bar repaint gate.
    let clock =
        glass_ui::time::format_panel_clock(now, state.runtime.hour12, &state.runtime.timezone);
    let clock_changed = clock != state.drawn_clock;
    let buffer_free = crate::has_free_slot(&state.panel);
    if crate::redraw_due(state.panel.dirty, clock_changed, buffer_free) && state.panel.size.0 > 0 {
        state.bar_zones = crate::draw_glass(state, &clock)?;
        state.drawn_clock = clock;
        state.panel.dirty = false;
    }
    Ok(())
}

fn step_lifecycle(state: &mut PanelLoop) -> Option<Result<(), String>> {
    let busy = state.notifyd.busy();
    let dt = state.lifecycle_now.elapsed();
    state.lifecycle_now = Instant::now();
    let mut events = vec![lifecycle::Event::Tick(dt)];
    if busy != state.last_busy {
        state.last_busy = busy;
        events.push(if busy {
            lifecycle::Event::WorkArrived
        } else {
            lifecycle::Event::WorkDrained
        });
    }
    for ev in events {
        let t = lifecycle::step(state.phase, ev);
        for eff in &t.effects {
            eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
        }
        state.phase = t.phase;
    }
    if state.notifyd.take_bus_lost() {
        let t = lifecycle::step(state.phase, lifecycle::Event::Disconnected);
        for eff in &t.effects {
            eprintln!("m0-panel: LIFECYCLE {}", lifecycle::effect_token(eff));
        }
        return Some(Err("session bus lost".to_string()));
    }
    if let lifecycle::Phase::Exited(reason) = state.phase {
        eprintln!("m0-panel: LIFECYCLE exit={}", reason.token());
        state.quit = Some(Ok(()));
        return Some(Ok(()));
    }
    None
}

fn reconcile_notify_popup(state: &mut PanelLoop) {
    if state.notifyd.take_dirty() {
        if matches!(state.popover, Some(PopoverKind::NotifyCenter)) {
            state.popover_dirty = true;
        }
        state.notify_view = if state.notifyd.serving() {
            state.notifyd.view()
        } else {
            None
        };
        match &state.notify_view {
            Some(v) => {
                let size =
                    glass_render::glass_notify_size(&state.fonts, state.runtime.font_scale, v);
                let needs_new = state
                    .panel
                    .notify_popup
                    .as_ref()
                    .is_none_or(|p| p.closed || p.size != size);
                if needs_new {
                    if let Some(p) = state.panel.notify_popup.take() {
                        p.destroy();
                    }
                    match popup::PopupSurface::new(
                        &state.panel.compositor,
                        &state.panel.shell,
                        &state.panel.shm,
                        &state.panel.blur,
                        state.runtime.glass.blur,
                        &state.qh,
                        popup::Placement::BelowRightEdge,
                        state.runtime.bar_height,
                        state.runtime.popup_above,
                        size,
                        state.panel.scale,
                    ) {
                        Ok(p) => {
                            state.panel.notify_popup = Some(p);
                            state.notify_popup_dirty = true;
                        }
                        Err(e) => eprintln!("m0-panel: NOTIFY_POPUP_FAILED reason={e}"),
                    }
                } else {
                    state.notify_popup_dirty = true;
                }
                state.notify_hover = None;
            }
            None => {
                if let Some(p) = state.panel.notify_popup.take() {
                    p.destroy();
                }
                state.notify_popup_dirty = false;
            }
        }
    }
    if state.panel.notify_popup.as_ref().is_some_and(|p| p.closed) {
        if let Some(p) = state.panel.notify_popup.take() {
            p.destroy();
        }
        state.notify_popup_dirty = false;
    }
    if state
        .panel
        .notify_popup
        .as_mut()
        .is_some_and(|p| p.apply_pending())
    {
        state.notify_popup_dirty = true;
    }
    if state.notify_popup_dirty {
        if let Some(v) = &state.notify_view {
            let desired =
                glass_render::glass_notify_size(&state.fonts, state.runtime.font_scale, v);
            if state
                .panel
                .notify_popup
                .as_ref()
                .is_some_and(|p| p.size != desired)
            {
                if let Some(p) = state.panel.notify_popup.take() {
                    p.destroy();
                }
                if let Ok(p) = popup::PopupSurface::new(
                    &state.panel.compositor,
                    &state.panel.shell,
                    &state.panel.shm,
                    &state.panel.blur,
                    state.runtime.glass.blur,
                    &state.qh,
                    popup::Placement::BelowRightEdge,
                    state.runtime.bar_height,
                    state.runtime.popup_above,
                    desired,
                    state.panel.scale,
                ) {
                    state.panel.notify_popup = Some(p);
                }
            }
        }
        let painted = state
            .panel
            .notify_popup
            .as_mut()
            .map(|p| match &state.notify_view {
                Some(v) => p.draw(
                    &state.qh,
                    &glass_render::paint_glass_notify(
                        p.size.0,
                        p.size.1,
                        p.scale,
                        &state.runtime.glass,
                        state.runtime.corner_radius,
                        &state.fonts,
                        state.runtime.font_scale,
                        v,
                        state.notify_hover,
                    ),
                ),
                None => Ok(false),
            });
        match painted {
            Some(Ok(true)) => state.notify_popup_dirty = false,
            Some(Ok(false)) => {}
            Some(Err(e)) => {
                eprintln!("m0-panel: NOTIFY_POPUP_DRAW_FAILED reason={e}");
                state.notify_popup_dirty = false;
            }
            None => state.notify_popup_dirty = false,
        }
    }
}

fn reconcile_power_popup(state: &mut PanelLoop) {
    if state.panel.power_popup.as_ref().is_some_and(|p| p.closed) {
        close_power_menu(state);
    }
    if state
        .panel
        .power_popup
        .as_mut()
        .is_some_and(|p| p.apply_pending())
    {
        state.power_popup_dirty = true;
    }
    if state.power_popup_dirty {
        match state.panel.power_popup.as_mut().map(|p| {
            p.draw(
                &state.qh,
                &glass_render::paint_glass_power_menu(
                    p.size.0,
                    p.size.1,
                    p.scale,
                    &state.runtime.glass,
                    state.runtime.corner_radius,
                    &state.fonts,
                    state.runtime.font_scale,
                    state.power_hover,
                    state.zh,
                ),
            )
        }) {
            Some(Ok(true)) => state.power_popup_dirty = false,
            Some(Ok(false)) => {}
            Some(Err(e)) => {
                eprintln!("m0-panel: POWER_POPUP_DRAW_FAILED reason={e}");
                state.power_popup_dirty = false;
            }
            None => state.power_popup_dirty = false,
        }
    }
}

fn reconcile_popover_popup(state: &mut PanelLoop, now: u64) {
    if state.panel.popover_popup.as_ref().is_some_and(|p| p.closed) {
        close_popover(state);
    }
    if state
        .panel
        .popover_popup
        .as_mut()
        .is_some_and(|p| p.apply_pending())
    {
        state.popover_dirty = true;
    }
    if !state.popover_dirty {
        return;
    }
    let Some(kind) = state.popover else {
        state.popover_dirty = false;
        return;
    };
    let history = if matches!(kind, PopoverKind::NotifyCenter) {
        state.notifyd.history()
    } else {
        Vec::new()
    };
    let desired = popovers::popover_size(
        kind,
        state.runtime.font_scale,
        history.len(),
        state.battery_detail.as_ref(),
        &state.sys_detail,
        state.audio_sinks.len(),
        &state.net_detail,
        state.zh,
    );
    if state
        .panel
        .popover_popup
        .as_ref()
        .is_some_and(|p| p.size != desired)
    {
        if let Some(p) = state.panel.popover_popup.take() {
            p.destroy();
        }
        if let Ok(p) = popup::PopupSurface::new(
            &state.panel.compositor,
            &state.panel.shell,
            &state.panel.shm,
            &state.panel.blur,
            state.runtime.glass.blur,
            &state.qh,
            popup::Placement::Popover,
            state.runtime.bar_height,
            state.runtime.popup_above,
            desired,
            state.panel.scale,
        ) {
            state.panel.popover_popup = Some(p);
        }
    }
    let today = glass_ui::time::current_date_parts(now, &state.runtime.timezone);
    let view = PopoverView {
        today,
        history: &history,
        dnd: state.notifyd.dnd(),
        battery_detail: state.battery_detail.as_ref(),
        brightness: state.sys.brightness,
        sys_detail: &state.sys_detail,
        volume: state.sys.volume,
        sinks: &state.audio_sinks,
        net_detail: &state.net_detail,
        hover: state.popover_hover,
        zh: state.zh,
        timezone: &state.runtime.timezone,
    };
    let painted = state.panel.popover_popup.as_mut().map(|p| {
        p.draw(
            &state.qh,
            &popovers::paint_popover(
                kind,
                p.size.0,
                p.size.1,
                p.scale,
                &state.runtime.glass,
                state.runtime.corner_radius,
                &state.fonts,
                state.runtime.font_scale,
                &view,
            ),
        )
    });
    match painted {
        Some(Ok(true)) => state.popover_dirty = false,
        Some(Ok(false)) => {}
        Some(Err(e)) => {
            eprintln!("m0-panel: POPOVER_DRAW_FAILED reason={e}");
            state.popover_dirty = false;
        }
        None => state.popover_dirty = false,
    }
}

fn reconcile_menu_popup(state: &mut PanelLoop) {
    if state.panel.popup.as_ref().is_some_and(|p| p.closed) {
        state.menu.close();
    }
    if !state.menu.is_open() && state.pending.is_none() {
        if let Some(p) = state.panel.popup.take() {
            p.destroy();
        }
        state.popup_dirty = false;
    }
    if let Some(p) = state.panel.popup.as_mut() {
        if p.apply_pending() {
            state.popup_dirty = true;
        }
    }
    if state.popup_dirty {
        match state.panel.popup.as_mut().map(|p| {
            p.draw(
                &state.qh,
                &glass_render::paint_glass_menu(
                    p.size.0,
                    p.size.1,
                    p.scale,
                    &state.runtime.glass,
                    state.runtime.corner_radius,
                    &state.fonts,
                    state.runtime.font_scale,
                    state.menu.items(),
                    state.menu.hover(),
                ),
            )
        }) {
            Some(Ok(true)) => state.popup_dirty = false,
            Some(Ok(false)) => {}
            Some(Err(e)) => {
                eprintln!("m0-panel: MENU_POPUP_DRAW_FAILED reason={e}");
                state.popup_dirty = false;
            }
            None => state.popup_dirty = false,
        }
    }
}

pub(crate) fn open_power_menu(state: &mut PanelLoop) {
    close_power_menu(state);
    let size = power_menu::menu_size_for(state.runtime.font_scale);
    match popup::PopupSurface::new(
        &state.panel.compositor,
        &state.panel.shell,
        &state.panel.shm,
        &state.panel.blur,
        state.runtime.glass.blur,
        &state.qh,
        popup::Placement::PowerMenu,
        state.runtime.bar_height,
        state.runtime.popup_above,
        size,
        state.panel.scale,
    ) {
        Ok(p) => {
            state.panel.power_popup = Some(p);
            state.power_open = true;
            state.power_hover = None;
            state.power_popup_dirty = true;
        }
        Err(e) => eprintln!("m0-panel: POWER_POPUP_FAILED reason={e}"),
    }
}

pub(crate) fn close_power_menu(state: &mut PanelLoop) {
    state.power_open = false;
    state.power_hover = None;
    state.power_popup_dirty = false;
    if let Some(p) = state.panel.power_popup.take() {
        p.destroy();
    }
}

pub(crate) fn open_popover(state: &mut PanelLoop, kind: PopoverKind) {
    close_popover(state);
    let hist_len = if matches!(kind, PopoverKind::NotifyCenter) {
        state.notifyd.history().len()
    } else {
        0
    };
    let size = popovers::popover_size(
        kind,
        state.runtime.font_scale,
        hist_len,
        state.battery_detail.as_ref(),
        &state.sys_detail,
        state.audio_sinks.len(),
        &state.net_detail,
        state.zh,
    );
    match popup::PopupSurface::new(
        &state.panel.compositor,
        &state.panel.shell,
        &state.panel.shm,
        &state.panel.blur,
        state.runtime.glass.blur,
        &state.qh,
        popup::Placement::Popover,
        state.runtime.bar_height,
        state.runtime.popup_above,
        size,
        state.panel.scale,
    ) {
        Ok(p) => {
            state.panel.popover_popup = Some(p);
            state.popover = Some(kind);
            state.popover_hover = None;
            state.popover_dirty = true;
        }
        Err(e) => eprintln!("m0-panel: POPOVER_FAILED reason={e}"),
    }
}

pub(crate) fn close_popover(state: &mut PanelLoop) {
    state.popover = None;
    state.popover_hover = None;
    state.popover_dirty = false;
    if let Some(p) = state.panel.popover_popup.take() {
        p.destroy();
    }
}

/// Keep the invisible click-catcher backdrop mapped iff any interactive popup is open
/// so clicking anywhere on the desktop wallpaper or another window dismisses it.
fn sync_backdrop(state: &mut PanelLoop) {
    let needs_backdrop = state.panel.popover_popup.is_some()
        || state.panel.power_popup.is_some()
        || state.panel.popup.is_some();
    if !needs_backdrop || state.panel.backdrop.as_ref().is_some_and(|b| b.closed) {
        state.panel.backdrop = None;
        return;
    }
    if state.panel.backdrop.is_none() {
        if let Ok(b) = crate::backdrop::BackdropSurface::new(
            &state.panel.compositor,
            &state.panel.shell,
            &state.panel.shm,
            state.panel.viewporter.as_ref(),
            &state.qh,
            state.runtime.bar_height,
            state.runtime.popup_above,
        ) {
            state.panel.backdrop = Some(b);
        }
    }
}
