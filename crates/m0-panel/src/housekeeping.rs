//! Panel housekeeping pass: drains workers, handles interactive bar/popup pointer
//! events (launcher, clickable tasklist, tray menus, notifications, volume/network,
//! session/power dropdown), and renders frosted-glass `Argb8888` frames.

use std::time::{Duration, Instant};

use glass_ui::sysinfo;

use crate::apploop::PanelLoop;
use crate::glass_render::{self, BarHit};
use crate::lifecycle;
use crate::notifyd;
use crate::popup;
use crate::power_menu;
use crate::state::{PointerTarget, SampleKind};

/// Linux input event button codes (`linux/input-event-codes.h`).
const BTN_LEFT: u32 = 272;
const BTN_RIGHT: u32 = 273;

/// Refresh sysfs/audio status at most every 5 seconds while active.
const SYS_POLL_INTERVAL: Duration = Duration::from_secs(5);

/// Drain worker state, reconcile popups, paint what is due, feed the
/// lifecycle layer. Returns `Err` on a lost session bus (terminal).
pub(crate) fn housekeeping(state: &mut PanelLoop) -> Result<(), String> {
    for line in state.panel.tasklist.take_log() {
        eprintln!("m0-panel: {line}");
    }
    for line in state.sni.drain_log() {
        eprintln!("m0-panel: {line}");
    }
    if state.sni.take_dirty() {
        state.panel.dirty = true;
    }
    for line in state.menu_handle.drain_log() {
        eprintln!("m0-panel: {line}");
    }
    for line in state.notifyd.drain_log() {
        eprintln!("m0-panel: {line}");
    }

    // Periodic lightweight sysfs check (network + battery; never wakes on its own).
    if state.last_sys_poll.elapsed() >= SYS_POLL_INTERVAL {
        let next_sys = sysinfo::SysStatus {
            net: sysinfo::read_network(),
            battery: sysinfo::read_battery(),
            volume: state.sys.volume,
        };
        if next_sys != state.sys {
            state.sys = next_sys;
            state.panel.dirty = true;
        }
        state.last_sys_poll = Instant::now();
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
                            popup::Placement::BelowChip { x: chip_x },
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
    }
    let now = crate::unix_now();

    // Pointer interaction across bar, tray menu, notification toast, and power menu.
    let samples = state.panel.take_pointer();
    if !samples.is_empty() {
        let tray = state.sni.tray_entries();
        let mut fetch: Option<(crate::menu_model::MenuAnchor, u32)> = None;
        for s in &samples {
            let x = s.x.max(0.0) as u32;
            match s.target {
                PointerTarget::Notify => match s.kind {
                    SampleKind::Enter | SampleKind::Motion => {
                        if let Some(v) = &state.notify_view {
                            let hover = glass_render::glass_notify_action_at(
                                &state.fonts,
                                state.runtime.font_scale,
                                v,
                                s.y,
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
                        if let Some(v) = &state.notify_view {
                            match glass_render::glass_notify_action_at(
                                &state.fonts,
                                state.runtime.font_scale,
                                v,
                                s.y,
                            )
                            .and_then(|row| v.actions.get(row))
                            {
                                Some((key, _)) => {
                                    state.notifyd.request(notifyd::UserAction::Invoke {
                                        id: v.id,
                                        key: key.clone(),
                                    })
                                }
                                None => state
                                    .notifyd
                                    .request(notifyd::UserAction::Dismiss { id: v.id }),
                            }
                        }
                    }
                    _ => {}
                },
                PointerTarget::Menu => match s.kind {
                    SampleKind::Enter | SampleKind::Motion => {
                        if state.menu.is_open() {
                            let before = state.menu.hover();
                            let row = glass_render::glass_menu_row_at(
                                s.y,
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
                            s.y,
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
                },
                PointerTarget::Power => match s.kind {
                    SampleKind::Enter | SampleKind::Motion => {
                        let hover = power_menu::row_at_for(s.y, state.runtime.font_scale);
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
                        if let Some(row) = power_menu::row_at_for(s.y, state.runtime.font_scale) {
                            if let Some(item) = power_menu::POWER_ITEMS.get(row) {
                                close_power_menu(state);
                                power_menu::execute(item.action);
                            }
                        } else {
                            close_power_menu(state);
                        }
                    }
                    _ => {}
                },
                PointerTarget::Bar => match s.kind {
                    SampleKind::Enter | SampleKind::Motion => {
                        if state.bar_hover_x != Some(x) {
                            state.bar_hover_x = Some(x);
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
                            if zone.hit == BarHit::Volume {
                                let delta = if s.scroll_y < 0.0 { 5 } else { -5 };
                                sysinfo::adjust_volume(Some(delta));
                                state.sys.volume = sysinfo::read_volume();
                                state.panel.dirty = true;
                            }
                        }
                    }
                    SampleKind::Press => {
                        let hit = hit_at(&state.bar_zones, x).map(|z| z.hit.clone());
                        match hit {
                            Some(BarHit::Launcher) => {
                                state.menu.close();
                                close_power_menu(state);
                                power_menu::spawn_detached("m0-launcher", &["--toggle"]);
                            }
                            Some(BarHit::Task { id }) => {
                                state.menu.close();
                                close_power_menu(state);
                                if let Some(seat) = state.panel.seat.as_ref() {
                                    state.panel.tasklist.click_window(id, seat);
                                    let _ = state.conn.flush();
                                }
                            }
                            Some(BarHit::Tray { index, x: chip_x }) => {
                                close_power_menu(state);
                                match tray.get(index).and_then(|e| e.menu.clone()) {
                                    Some(a)
                                        if !state.menu.is_open()
                                            || state.menu.anchor() != Some(&a) =>
                                    {
                                        state.menu.begin_open();
                                        fetch = Some((a, chip_x));
                                    }
                                    Some(_) | None => state.menu.close(),
                                }
                            }
                            Some(BarHit::Volume) => {
                                state.menu.close();
                                close_power_menu(state);
                                if s.button == BTN_RIGHT {
                                    sysinfo::adjust_volume(None);
                                    state.sys.volume = sysinfo::read_volume();
                                    state.panel.dirty = true;
                                } else if s.button == 0 || s.button == BTN_LEFT {
                                    power_menu::spawn_detached("pavucontrol", &[]);
                                }
                            }
                            Some(BarHit::Network) => {
                                state.menu.close();
                                close_power_menu(state);
                                power_menu::spawn_detached("nm-connection-editor", &[]);
                            }
                            Some(BarHit::Power) => {
                                state.menu.close();
                                if state.power_open {
                                    close_power_menu(state);
                                } else {
                                    open_power_menu(state);
                                }
                            }
                            None => {
                                state.menu.close();
                                close_power_menu(state);
                            }
                        }
                    }
                    _ => {}
                },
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

    // Reconcile notification toast popup.
    if state.notifyd.take_dirty() {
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
        // Recreate notification popup if a live font-size reload changed its desired size.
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

    // Reconcile power menu popup.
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

    // Lifecycle check.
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
        return Err("session bus lost".to_string());
    }
    if let lifecycle::Phase::Exited(reason) = state.phase {
        eprintln!("m0-panel: LIFECYCLE exit={}", reason.token());
        state.quit = Some(Ok(()));
        return Ok(());
    }

    // Reconcile tray menu popup.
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

    // Panel bar repaint gate.
    let clock =
        glass_ui::time::format_panel_clock(now, state.runtime.hour12, &state.runtime.timezone);
    let second_changed = clock != state.drawn_clock;
    let buffer_free = crate::has_free_slot(&state.panel);
    if crate::redraw_due(state.panel.dirty, second_changed, buffer_free) && state.panel.size.0 > 0 {
        state.bar_zones = crate::draw_glass(state, &clock)?;
        state.drawn_clock = clock;
        state.panel.dirty = false;
    }
    Ok(())
}

fn hit_at(zones: &[glass_render::BarZone], x: u32) -> Option<&glass_render::BarZone> {
    zones.iter().find(|z| x >= z.x && x < z.x + z.w)
}

fn open_power_menu(state: &mut PanelLoop) {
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

fn close_power_menu(state: &mut PanelLoop) {
    state.power_open = false;
    state.power_hover = None;
    state.power_popup_dirty = false;
    if let Some(p) = state.panel.power_popup.take() {
        p.destroy();
    }
}
