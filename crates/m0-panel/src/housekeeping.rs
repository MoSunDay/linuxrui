//! One panel housekeeping pass (T6.5 idle fix): the body the old 50 ms
//! tick loop ran 20 times per second, now running once per wakeup.
//!
//! The pass is idempotent and cheap when nothing changed: a few atomic
//! loads and non-blocking channel drains. Every worker publishes first
//! and wakes the loop afterwards (`wake.rs`), so a wakeup always has
//! fresh state to reconcile; with no events the next wakeup is the 1 Hz
//! clock tick (see `apploop.rs`).

use crate::apploop::PanelLoop;
use crate::lifecycle;
use crate::menu_model;
use crate::notifyd;
use crate::popup;
use crate::render;
use crate::state::{PointerTarget, SampleKind};

/// Drain worker state, reconcile popups, paint what is due, feed the
/// lifecycle layer. Returns `Err` on a lost session bus (terminal).
pub(crate) fn housekeeping(state: &mut PanelLoop) -> Result<(), String> {
    // Tasklist diagnostics are log-stable tokens (TASKLIST_*); drained
    // once per tick so bursts collapse into ordered lines.
    for line in state.panel.tasklist.take_log() {
        eprintln!("m0-panel: {line}");
    }
    // SNI diagnostics (SNI_*): same drain-then-log convention.
    for line in state.sni.drain_log() {
        eprintln!("m0-panel: {line}");
    }
    if state.sni.take_dirty() {
        state.panel.dirty = true;
    }
    // T4.4 menu diagnostics (MENU_*): same drain-then-log convention.
    for line in state.menu_handle.drain_log() {
        eprintln!("m0-panel: {line}");
    }
    // T4.5 notification diagnostics (NOTIFY_*/LIFECYCLE): same
    // drain-then-log convention.
    for line in state.notifyd.drain_log() {
        eprintln!("m0-panel: {line}");
    }
    // Fetch replies whose generation still matches open the popup at
    // their chip; failures keep the menu closed (worker already
    // logged MENU_OPEN_FAILED).
    while let Some((gen, result)) = state.menu_handle.take_result() {
        if gen != state.menu.generation() {
            continue; // stale reply (menu closed or superseded)
        }
        match result {
            Ok(items) => {
                if let Some((anchor, chip_x)) = state.pending.take() {
                    if state.menu.open_menu(gen, anchor, items) {
                        let size = menu_model::menu_size(state.menu.items());
                        match popup::PopupSurface::new(
                            &state.panel.compositor,
                            &state.panel.shell,
                            &state.panel.shm,
                            &state.qh,
                            popup::Placement::BelowChip { x: chip_x },
                            state.runtime.bar_height,
                            state.runtime.popup_above,
                            size,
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
    let now = crate::unix_now();
    // Every redraw, dirty or clock-driven, waits for the compositor to
    // release the previous buffer: committing a wl_shm buffer the
    // compositor still scans out would tear the bar.
    // T4.4 pointer interaction: bar chips toggle menus, popup rows
    // hover and activate. Pure decisions live in menu_model/render;
    // this is the event plumbing only.
    let samples = state.panel.take_pointer();
    if !samples.is_empty() {
        let clock = render::clock_text(now, state.runtime.hour12);
        let chips = state.panel.tasklist.chips();
        let tray_menus = state.sni.tray_with_menus();
        let tray: Vec<String> = tray_menus.iter().map(|(t, _)| t.clone()).collect();
        let mut fetch: Option<(menu_model::MenuAnchor, u32)> = None;
        for s in &samples {
            let (x, y) = (s.x.max(0.0) as u32, s.y.max(0.0) as u32);
            match s.target {
                PointerTarget::Notify => match s.kind {
                    SampleKind::Enter | SampleKind::Motion => {
                        if let Some(v) = &state.notify_view {
                            let hover = render::notify_action_at(v, s.y);
                            if hover != state.notify_hover {
                                state.notify_hover = hover;
                                state.notify_popup_dirty = true;
                            }
                        }
                    }
                    SampleKind::Press => {
                        // A press on the popup either invokes an
                        // action row or dismisses; any open tray
                        // menu closes with it.
                        state.menu.close();
                        if let Some(v) = &state.notify_view {
                            match render::notify_action_at(v, s.y)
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
                            state.menu.hover_at(menu_model::row_at(y));
                            if state.menu.hover() != before {
                                state.popup_dirty = true;
                            }
                        }
                    }
                    SampleKind::Press if state.menu.is_open() => {
                        if let Some(row) = menu_model::row_at(y) {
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
                PointerTarget::Bar if s.kind == SampleKind::Press => {
                    match render::tray_chip_at(
                        state.panel.size.0,
                        crate::LABEL,
                        &clock,
                        &chips,
                        &tray,
                        x,
                    ) {
                        Some((i, chip_x, _)) => {
                            match tray_menus.get(i).and_then(|(_, a)| a.clone()) {
                                Some(a)
                                    if !state.menu.is_open() || state.menu.anchor() != Some(&a) =>
                                {
                                    state.menu.begin_open();
                                    fetch = Some((a, chip_x));
                                }
                                // Same chip again or a menu-less chip: shut.
                                Some(_) | None => state.menu.close(),
                            }
                        }
                        // Press elsewhere on the bar dismisses.
                        None => state.menu.close(),
                    }
                }
                _ => {}
            }
        }
        if let Some((a, x)) = fetch {
            state
                .menu_handle
                .request_fetch(state.menu.generation(), a.clone());
            state.pending = Some((a, x));
        }
    }
    // T4.5 notification popup reconcile: the worker's snapshot
    // drives a Top|RIGHT popup of exactly the view's size; a view
    // change recreates it only when the size changed (no flicker).
    if state.notifyd.take_dirty() {
        state.notify_view = if state.notifyd.serving() {
            state.notifyd.view()
        } else {
            None // name taken: diagnostics only, never a popup
        };
        match &state.notify_view {
            Some(v) => {
                let size = render::notify_size(v);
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
                        &state.qh,
                        popup::Placement::BelowRightEdge,
                        state.runtime.bar_height,
                        state.runtime.popup_above,
                        size,
                    ) {
                        Ok(p) => {
                            state.panel.notify_popup = Some(p);
                            state.notify_popup_dirty = true;
                        }
                        Err(e) => {
                            eprintln!("m0-panel: NOTIFY_POPUP_FAILED reason={e}")
                        }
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
        let painted = state
            .panel
            .notify_popup
            .as_mut()
            .map(|p| match &state.notify_view {
                Some(v) => p.draw(
                    &state.qh,
                    &render::notify_paint(
                        p.size.0,
                        p.size.1,
                        &state.runtime.palette,
                        v,
                        state.notify_hover,
                    ),
                ),
                None => Ok(false),
            });
        match painted {
            Some(Ok(true)) => state.notify_popup_dirty = false,
            Some(Ok(false)) => {} // buffer busy: retry next tick
            Some(Err(e)) => {
                eprintln!("m0-panel: NOTIFY_POPUP_DRAW_FAILED reason={e}");
                state.notify_popup_dirty = false;
            }
            None => state.notify_popup_dirty = false,
        }
    }
    // T4.5 lifecycle: panel mode absorbs work events (resident); the
    // tokens only ever fire here for disconnect (断连即退出).
    let busy = state.notifyd.busy();
    let dt = state.lifecycle_now.elapsed();
    state.lifecycle_now = std::time::Instant::now();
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
    // A server-closed popup closes the menu; a closed menu unmaps its
    // popup — unless a fetch is still in flight (begin_open keeps
    // the menu "closed" until its reply lands).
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
                &render::menu_paint(
                    p.size.0,
                    p.size.1,
                    &state.runtime.palette,
                    state.menu.items(),
                    state.menu.hover(),
                ),
            )
        }) {
            Some(Ok(true)) => state.popup_dirty = false,
            Some(Ok(false)) => {} // buffer busy: retry next tick
            Some(Err(e)) => {
                eprintln!("m0-panel: MENU_POPUP_DRAW_FAILED reason={e}");
                state.popup_dirty = false;
            }
            None => state.popup_dirty = false,
        }
    }
    // Repaint gate on the rendered digits, not the raw second: the 12h
    // label has no seconds, so a 1 Hz repaint would burn the idle budget
    // on a frame that is byte-identical to the last one.
    let clock = render::clock_text(now, state.runtime.hour12);
    let second_changed = clock != state.drawn_clock;
    let buffer_free = crate::has_free_slot(&state.panel);
    if crate::redraw_due(state.panel.dirty, second_changed, buffer_free) && state.panel.size.0 > 0 {
        crate::draw(
            &state.conn,
            &state.sni,
            &state.qh,
            &mut state.panel,
            &state.runtime.palette,
            state.runtime.hour12,
            now,
        )?;
        state.drawn_clock = clock;
        state.panel.dirty = false;
    }
    Ok(())
}
