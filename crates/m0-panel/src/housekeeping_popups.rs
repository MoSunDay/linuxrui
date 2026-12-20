//! Floating frosted-glass popup reconciliation (notification toasts, power
//! menu, interactive popovers, and tray menus) split out of `housekeeping.rs`.

use crate::apploop::PanelLoop;
use crate::glass_render;
use crate::housekeeping::{close_popover, close_power_menu};
use crate::popovers::{self, PopoverKind, PopoverView};
use crate::popup;

pub(crate) fn reconcile_notify_popup(state: &mut PanelLoop) {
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
            .map(|p| match (&state.notify_view, p.can_draw()) {
                (Some(v), true) => p.draw(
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
                _ => Ok(false),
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

pub(crate) fn reconcile_power_popup(state: &mut PanelLoop) {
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
            if !p.can_draw() {
                return Ok(false);
            }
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

pub(crate) fn reconcile_popover_popup(state: &mut PanelLoop, now: u64) {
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
    if !state.panel.popover_popup.as_ref().is_some_and(|p| p.can_draw()) {
        return;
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

pub(crate) fn reconcile_menu_popup(state: &mut PanelLoop) {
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
            if !p.can_draw() {
                return Ok(false);
            }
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
