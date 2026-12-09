//! Frosted-glass CJK software renderer for `m0-panel` and all its popups.
//!
//! Renders premultiplied `Argb8888` frames (supporting integer HiDPI `scale`
//! 1..=4 for razor-sharp rendering on fractional-scale Wayland outputs) using
//! `glass-ui`'s SDF rounded surfaces, unified [`FontScale`] metrics, `text-core`
//! Noto CJK/Latin font shaping, and freedesktop icons.

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, wrap_lines, FontScale};
use glass_ui::icons::IconCache;
use glass_ui::palette::{GlassPalette, Rgba};
use glass_ui::sysinfo::{NetStatus, SysStatus};
use text_core::FontStack;

use crate::menu_model::MenuItem;
use crate::notify_model::{NotifyView, NOTIFY_MAX_BODY_LINES, NOTIFY_W};
use crate::power_menu::{self, POWER_ITEMS, POWER_PAD};
use crate::sni::TrayEntry;
use crate::tasklist::TaskItem;

/// Horizontal hit-box target on the panel bar (logical coordinates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarHit {
    Launcher,
    Task { id: u64 },
    Tray { index: usize, x: u32 },
    Volume,
    Network,
    Power,
}

/// Placed clickable zone on the bar (logical px).
#[derive(Debug, Clone)]
pub struct BarZone {
    pub x: u32,
    pub w: u32,
    pub hit: BarHit,
}

/// Paint the frosted-glass panel bar at `scale` (1..=4) and return logical interactive hit zones.
#[allow(clippy::too_many_arguments)]
pub fn paint_glass_bar(
    width: u32,
    height: u32,
    scale: u32,
    pal: &GlassPalette,
    fonts: &FontStack,
    font: FontScale,
    icons: &mut IconCache,
    tasks: &[TaskItem],
    tray: &[TrayEntry],
    sys: &SysStatus,
    clock: &str,
    hover_x: Option<u32>,
    zh: bool,
    popup_above: bool,
) -> (Vec<u8>, Vec<BarZone>) {
    let s = scale.clamp(1, 4);
    let bw = width * s;
    let bh = height * s;
    let mut buf = vec![0u8; (bw * bh * 4) as usize];
    let mut zones = Vec::new();
    if width < 64 || height < 20 {
        return (buf, zones);
    }
    let mut c = Canvas::new(&mut buf, bw, bh);
    c.clear_transparent();
    c.fill_glass_surface(0, 0, bw, bh, 0.0, pal);

    // Subtle accent divider on the desktop-facing edge of the bar.
    let edge_h = s;
    let edge_y = if popup_above {
        0
    } else {
        bh.saturating_sub(edge_h)
    };
    c.fill_rect(0, edge_y as i32, bw, edge_h, pal.border);

    let f = font.scaled(s);
    let bar_pad_x = 10 * s;
    let pill_gap = 6 * s;
    let pill_pad_x = 10 * s;
    let icon_sz = font.body_px.clamp(14, 22) * s;
    let task_max_w = (font.body_px * 12).clamp(168, 250) * s;
    let task_min_w = (font.body_px * 5).clamp(68, 112) * s;
    let pill_h = height
        .saturating_sub(8)
        .max(font.body_px + 8)
        .min(height.saturating_sub(2))
        * s;
    let pill_y = ((bh.saturating_sub(pill_h)) / 2) as i32;
    let pill_r = (pill_h as f32 * 0.28).min(9.0 * s as f32);
    let hover_bx = hover_x.map(|hx| hx * s);
    let hovered = |x: u32, w: u32| hover_bx.is_some_and(|hx| hx >= x && hx < x + w);

    // ------------------------------------------------------------------
    // 1. Left: Apps launcher pill
    // ------------------------------------------------------------------
    let apps_label = if zh { "应用" } else { "Apps" };
    let apps_shaped = fonts.shape(apps_label, f.body_px);
    let apps_w = pill_pad_x + icon_sz + 6 * s + apps_shaped.width_px + pill_pad_x;
    let apps_x = bar_pad_x;
    let apps_bg = if hovered(apps_x, apps_w) {
        pal.pill_hover
    } else {
        pal.pill_bg
    };
    c.fill_rounded_rect(apps_x as i32, pill_y, apps_w, pill_h, pill_r, apps_bg);
    c.stroke_rounded_rect(
        apps_x as i32,
        pill_y,
        apps_w,
        pill_h,
        pill_r,
        s as f32,
        pal.border,
    );
    let icon_y = pill_y + ((pill_h.saturating_sub(icon_sz)) / 2) as i32;
    c.draw_apps_icon((apps_x + pill_pad_x) as i32, icon_y, icon_sz, pal.accent);
    let text_y = pill_y + ((pill_h.saturating_sub(apps_shaped.height_px)) / 2) as i32;
    c.draw_shaped(
        (apps_x + pill_pad_x + icon_sz + 6 * s) as i32,
        text_y,
        &apps_shaped,
        pal.text,
    );
    zones.push(BarZone {
        x: apps_x / s,
        w: apps_w.div_ceil(s),
        hit: BarHit::Launcher,
    });
    let left_start = apps_x + apps_w + pill_gap + 4 * s;

    // ------------------------------------------------------------------
    // 2. Right-to-left: Power, Clock, Battery, Network, Volume, Tray
    // ------------------------------------------------------------------
    let mut right_cursor = bw.saturating_sub(bar_pad_x);

    // Power button
    let pwr_w = pill_h.max(30 * s);
    if right_cursor > left_start + pwr_w {
        right_cursor -= pwr_w;
        let bg = if hovered(right_cursor, pwr_w) {
            pal.pill_hover
        } else {
            pal.pill_bg
        };
        c.fill_rounded_rect(right_cursor as i32, pill_y, pwr_w, pill_h, pill_r, bg);
        let ix = right_cursor as i32 + ((pwr_w.saturating_sub(icon_sz)) / 2) as i32;
        c.draw_power_icon(ix, icon_y, icon_sz, pal.text);
        zones.push(BarZone {
            x: right_cursor / s,
            w: pwr_w.div_ceil(s),
            hit: BarHit::Power,
        });
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // Clock pill
    let clock_shaped = fonts.shape(clock, f.body_px);
    let clock_w = clock_shaped.width_px + pill_pad_x * 2;
    if right_cursor > left_start + clock_w {
        right_cursor -= clock_w;
        c.fill_rounded_rect(
            right_cursor as i32,
            pill_y,
            clock_w,
            pill_h,
            pill_r,
            pal.pill_bg,
        );
        let cy = pill_y + ((pill_h.saturating_sub(clock_shaped.height_px)) / 2) as i32;
        c.draw_shaped(
            (right_cursor + pill_pad_x) as i32,
            cy,
            &clock_shaped,
            pal.text,
        );
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // Battery pill (laptops only)
    if let Some(bat) = sys.battery {
        let bat_text = if bat.charging {
            format!("+{}%", bat.percent)
        } else {
            format!("{}%", bat.percent)
        };
        let shaped = fonts.shape(&bat_text, f.body_px);
        let bat_w = shaped.width_px + pill_pad_x * 2;
        if right_cursor > left_start + bat_w {
            right_cursor -= bat_w;
            let color = if bat.charging {
                pal.success
            } else if bat.percent <= 20 {
                pal.warning
            } else {
                pal.text
            };
            c.fill_rounded_rect(
                right_cursor as i32,
                pill_y,
                bat_w,
                pill_h,
                pill_r,
                pal.pill_bg,
            );
            let ty = pill_y + ((pill_h.saturating_sub(shaped.height_px)) / 2) as i32;
            c.draw_shaped((right_cursor + pill_pad_x) as i32, ty, &shaped, color);
            right_cursor = right_cursor.saturating_sub(pill_gap);
        }
    }

    // Network pill
    let net_online = !matches!(sys.net, NetStatus::Offline);
    let net_w = pill_h.max(30 * s);
    if right_cursor > left_start + net_w {
        right_cursor -= net_w;
        let bg = if hovered(right_cursor, net_w) {
            pal.pill_hover
        } else {
            pal.pill_bg
        };
        c.fill_rounded_rect(right_cursor as i32, pill_y, net_w, pill_h, pill_r, bg);
        let ix = right_cursor as i32 + ((net_w.saturating_sub(icon_sz)) / 2) as i32;
        c.draw_network_icon(
            ix,
            icon_y,
            icon_sz,
            net_online,
            if net_online { pal.text } else { pal.text_muted },
        );
        zones.push(BarZone {
            x: right_cursor / s,
            w: net_w.div_ceil(s),
            hit: BarHit::Network,
        });
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // Volume pill
    let (vol_muted, vol_label) = match sys.volume {
        Some(v) if v.muted => (true, if zh { "静音" } else { "Mute" }.to_string()),
        Some(v) => (false, format!("{}%", v.percent)),
        None => (false, String::new()),
    };
    let vol_shaped = if vol_label.is_empty() {
        None
    } else {
        Some(fonts.shape(&vol_label, f.body_px))
    };
    let vol_w = match &vol_shaped {
        Some(sh) => pill_pad_x + icon_sz + 5 * s + sh.width_px + pill_pad_x,
        None => pill_h.max(30 * s),
    };
    if right_cursor > left_start + vol_w {
        right_cursor -= vol_w;
        let bg = if hovered(right_cursor, vol_w) {
            pal.pill_hover
        } else {
            pal.pill_bg
        };
        c.fill_rounded_rect(right_cursor as i32, pill_y, vol_w, pill_h, pill_r, bg);
        let ix = if vol_shaped.is_some() {
            (right_cursor + pill_pad_x) as i32
        } else {
            right_cursor as i32 + ((vol_w.saturating_sub(icon_sz)) / 2) as i32
        };
        c.draw_volume_icon(ix, icon_y, icon_sz, vol_muted, pal.text);
        if let Some(sh) = &vol_shaped {
            let ty = pill_y + ((pill_h.saturating_sub(sh.height_px)) / 2) as i32;
            c.draw_shaped(ix + (icon_sz + 5 * s) as i32, ty, sh, pal.text_muted);
        }
        zones.push(BarZone {
            x: right_cursor / s,
            w: vol_w.div_ceil(s),
            hit: BarHit::Volume,
        });
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // SNI Tray items (placed right-to-left before volume)
    for (idx, item) in tray.iter().enumerate().rev() {
        let icon = if !item.icon_name.is_empty() {
            icons.get(&item.icon_name, icon_sz).cloned()
        } else {
            None
        };
        let (tw, text_opt) = if icon.is_some() {
            (pill_h.max(28 * s), None)
        } else {
            let sh = shape_elided(fonts, &item.label, f.small_px, 84 * s);
            (sh.width_px + pill_pad_x * 2, Some(sh))
        };
        if right_cursor <= left_start + tw + pill_gap {
            break;
        }
        right_cursor -= tw;
        let bg = if hovered(right_cursor, tw) {
            pal.pill_hover
        } else {
            pal.pill_bg
        };
        c.fill_rounded_rect(right_cursor as i32, pill_y, tw, pill_h, pill_r, bg);
        if let Some(ic) = icon {
            let ix = right_cursor as i32 + ((tw.saturating_sub(ic.width)) / 2) as i32;
            let iy = pill_y + ((pill_h.saturating_sub(ic.height)) / 2) as i32;
            c.blit_icon(ix, iy, &ic);
        } else if let Some(sh) = text_opt {
            let ty = pill_y + ((pill_h.saturating_sub(sh.height_px)) / 2) as i32;
            c.draw_shaped((right_cursor + pill_pad_x) as i32, ty, &sh, pal.accent);
        }
        zones.push(BarZone {
            x: right_cursor / s,
            w: tw.div_ceil(s),
            hit: BarHit::Tray {
                index: idx,
                x: right_cursor / s,
            },
        });
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // ------------------------------------------------------------------
    // 3. Center-Left: Interactive Tasklist Window Pills
    // ------------------------------------------------------------------
    let task_avail = right_cursor.saturating_sub(left_start + pill_gap);
    if !tasks.is_empty() && task_avail >= task_min_w {
        let count = tasks.len() as u32;
        let total_gaps = pill_gap * count.saturating_sub(1);
        let ideal_w =
            ((task_avail.saturating_sub(total_gaps)) / count).clamp(task_min_w, task_max_w);
        let mut x = left_start;
        for task in tasks {
            if x + ideal_w > right_cursor {
                break;
            }
            let is_hover = hovered(x, ideal_w);
            let bg = if task.activated {
                pal.pill_active
            } else if is_hover {
                pal.pill_hover
            } else {
                pal.pill_bg
            };
            c.fill_rounded_rect(x as i32, pill_y, ideal_w, pill_h, pill_r, bg);
            if task.activated {
                c.stroke_rounded_rect(
                    x as i32,
                    pill_y,
                    ideal_w,
                    pill_h,
                    pill_r,
                    s as f32,
                    pal.accent.with_alpha(150),
                );
                let bar_w = (ideal_w / 3).clamp(18 * s, 44 * s);
                let bx = x + (ideal_w - bar_w) / 2;
                let by = pill_y + pill_h as i32 - (3 * s) as i32;
                c.fill_rounded_rect(bx as i32, by, bar_w, 2 * s, s as f32, pal.accent);
            }

            let app_icon = if !task.app_id.is_empty() {
                if let Some(ic) = icons.get(&task.app_id, icon_sz).cloned() {
                    Some(ic)
                } else {
                    icons
                        .get(&task.app_id.to_ascii_lowercase(), icon_sz)
                        .cloned()
                }
            } else {
                None
            };
            let text_x = if let Some(ic) = app_icon {
                let ix = (x + 8 * s) as i32;
                let iy = pill_y + ((pill_h.saturating_sub(ic.height)) / 2) as i32;
                c.blit_icon(ix, iy, &ic);
                x + 8 * s + icon_sz + 6 * s
            } else {
                x + pill_pad_x
            };
            let max_text_w = (x + ideal_w).saturating_sub(text_x + 8 * s);
            let shaped = shape_elided(fonts, task.display_label(), f.body_px, max_text_w);
            let ink = if task.activated {
                pal.text
            } else if task.minimized {
                pal.text_muted.with_alpha(165)
            } else {
                pal.text_muted
            };
            let ty = pill_y + ((pill_h.saturating_sub(shaped.height_px)) / 2) as i32;
            c.draw_shaped(text_x as i32, ty, &shaped, ink);

            zones.push(BarZone {
                x: x / s,
                w: ideal_w.div_ceil(s),
                hit: BarHit::Task { id: task.id },
            });
            x += ideal_w + pill_gap;
        }
    }

    (buf, zones)
}

pub fn glass_menu_row_h(font: FontScale) -> u32 {
    (font.body_px * 155 / 100 + 10).max(34)
}

/// Compute logical size for the frosted-glass DBusMenu popup.
pub fn glass_menu_size(fonts: &FontStack, font: FontScale, items: &[MenuItem]) -> (u32, u32) {
    let max_text = items
        .iter()
        .map(|i| fonts.shape(&i.label, font.body_px).width_px)
        .max()
        .unwrap_or(80);
    let row_h = glass_menu_row_h(font);
    let w = (max_text + 36).clamp(160, 360);
    let h = items.len() as u32 * row_h + 16;
    (w, h.max(48))
}

/// Row index for a logical pointer `y` inside the frosted-glass DBusMenu popup.
pub fn glass_menu_row_at(y: f64, count: usize, font: FontScale) -> Option<usize> {
    if y < 8.0 {
        return None;
    }
    let row = ((y - 8.0) / glass_menu_row_h(font) as f64) as usize;
    (row < count).then_some(row)
}

/// Paint the frosted-glass DBusMenu popup at `scale` (full Unicode/CJK).
#[allow(clippy::too_many_arguments)]
pub fn paint_glass_menu(
    width: u32,
    height: u32,
    scale: u32,
    pal: &GlassPalette,
    radius: u32,
    fonts: &FontStack,
    font: FontScale,
    items: &[MenuItem],
    hover: Option<usize>,
) -> Vec<u8> {
    let s = scale.clamp(1, 4);
    let bw = width * s;
    let bh = height * s;
    let f = font.scaled(s);
    let row_h = glass_menu_row_h(font) * s;
    let item_h = row_h.saturating_sub(4 * s);
    let mut buf = vec![0u8; (bw * bh * 4) as usize];
    let mut c = Canvas::new(&mut buf, bw, bh);
    c.clear_transparent();
    c.fill_glass_surface(0, 0, bw, bh, (radius * s) as f32, pal);

    for (idx, item) in items.iter().enumerate() {
        let y0 = 8 * s + idx as u32 * row_h;
        if hover == Some(idx) && item.enabled {
            c.fill_rounded_rect(
                (6 * s) as i32,
                y0 as i32,
                bw.saturating_sub(12 * s),
                item_h,
                (7 * s) as f32,
                pal.accent_soft,
            );
        }
        let ink = if !item.enabled {
            pal.text_muted.with_alpha(150)
        } else if hover == Some(idx) {
            pal.text_on_accent
        } else {
            pal.text
        };
        let shaped = shape_elided(fonts, &item.label, f.body_px, bw.saturating_sub(28 * s));
        let ty = y0 as i32 + ((item_h.saturating_sub(shaped.height_px)) / 2) as i32;
        c.draw_shaped((14 * s) as i32, ty, &shaped, ink);
    }
    buf
}

fn notify_card_w(font: FontScale) -> u32 {
    NOTIFY_W.max((font.body_px * 25).min(560))
}

fn notify_metrics(font: FontScale) -> (u32, u32, u32) {
    let summary_h = (font.title_px * 145 / 100).max(font.title_px + 8);
    let line_h = (font.body_px * 145 / 100).max(font.body_px + 6);
    let action_h = (font.body_px * 155 / 100 + 10).max(34);
    (summary_h, line_h, action_h)
}

/// Logical layout metrics for a frosted-glass CJK notification toast:
/// `(height, body_lines, actions_y0)`.
pub fn glass_notify_layout(
    fonts: &FontStack,
    font: FontScale,
    view: &NotifyView,
) -> (u32, u32, u32) {
    let card_w = notify_card_w(font);
    let body_w = card_w.saturating_sub(32);
    let (summary_h, line_h, action_h) = notify_metrics(font);
    let body_lines = wrap_lines(
        fonts,
        &view.body,
        font.body_px,
        body_w,
        NOTIFY_MAX_BODY_LINES as usize,
    )
    .len() as u32;
    let mut y = 14 + summary_h;
    if body_lines > 0 {
        y += 6 + body_lines * line_h;
    }
    let actions_y0 = y + if view.actions.is_empty() { 0 } else { 10 };
    let h = actions_y0 + view.actions.len() as u32 * action_h + 14;
    (h.max(64), body_lines, actions_y0)
}

pub fn glass_notify_size(fonts: &FontStack, font: FontScale, view: &NotifyView) -> (u32, u32) {
    (
        notify_card_w(font),
        glass_notify_layout(fonts, font, view).0,
    )
}

pub fn glass_notify_action_at(
    fonts: &FontStack,
    font: FontScale,
    view: &NotifyView,
    y: f64,
) -> Option<usize> {
    let (_, _, actions_y0) = glass_notify_layout(fonts, font, view);
    let (_, _, action_h) = notify_metrics(font);
    if y < actions_y0 as f64 {
        return None;
    }
    let row = ((y - actions_y0 as f64) / action_h as f64) as usize;
    (row < view.actions.len()).then_some(row)
}

/// Paint a frosted-glass CJK notification toast card at `scale`.
#[allow(clippy::too_many_arguments)]
pub fn paint_glass_notify(
    width: u32,
    height: u32,
    scale: u32,
    pal: &GlassPalette,
    radius: u32,
    fonts: &FontStack,
    font: FontScale,
    view: &NotifyView,
    hover: Option<usize>,
) -> Vec<u8> {
    let s = scale.clamp(1, 4);
    let bw = width * s;
    let bh = height * s;
    let f = font.scaled(s);
    let (summary_h, line_h, action_h) = notify_metrics(font);
    let mut buf = vec![0u8; (bw * bh * 4) as usize];
    let mut c = Canvas::new(&mut buf, bw, bh);
    c.clear_transparent();
    c.fill_glass_surface(0, 0, bw, bh, (radius * s) as f32, pal);

    // Accent pill strip on left edge for visual hierarchy.
    c.fill_rounded_rect(
        (6 * s) as i32,
        (12 * s) as i32,
        3 * s,
        bh.saturating_sub(24 * s),
        1.5 * s as f32,
        pal.accent,
    );

    let summary = shape_elided(fonts, &view.summary, f.title_px, bw.saturating_sub(32 * s));
    c.draw_shaped((18 * s) as i32, (14 * s) as i32, &summary, pal.text);

    let body_w = bw.saturating_sub(32 * s);
    let lines = wrap_lines(
        fonts,
        &view.body,
        f.body_px,
        body_w,
        NOTIFY_MAX_BODY_LINES as usize,
    );
    let body_y0 = (14 + summary_h + 6) * s;
    for (i, line) in lines.iter().enumerate() {
        c.draw_shaped(
            (18 * s) as i32,
            (body_y0 + i as u32 * line_h * s) as i32,
            line,
            pal.text_muted,
        );
    }

    let (_, _, actions_y0) = glass_notify_layout(fonts, font, view);
    let btn_h = action_h.saturating_sub(6) * s;
    for (row, (_, label)) in view.actions.iter().enumerate() {
        let y0 = (actions_y0 + row as u32 * action_h) * s;
        let bg = if hover == Some(row) {
            pal.accent_soft
        } else {
            pal.pill_bg
        };
        let ink = if hover == Some(row) {
            pal.text_on_accent
        } else {
            pal.text
        };
        c.fill_rounded_rect(
            (16 * s) as i32,
            y0 as i32,
            bw.saturating_sub(32 * s),
            btn_h,
            (7 * s) as f32,
            bg,
        );
        let sh = shape_elided(fonts, label, f.body_px, bw.saturating_sub(52 * s));
        let ty = y0 as i32 + ((btn_h.saturating_sub(sh.height_px)) / 2) as i32;
        c.draw_shaped((26 * s) as i32, ty, &sh, ink);
    }
    buf
}

/// Paint the frosted-glass Session / Power dropdown popup at `scale`.
#[allow(clippy::too_many_arguments)]
pub fn paint_glass_power_menu(
    width: u32,
    height: u32,
    scale: u32,
    pal: &GlassPalette,
    radius: u32,
    fonts: &FontStack,
    font: FontScale,
    hover: Option<usize>,
    zh: bool,
) -> Vec<u8> {
    let s = scale.clamp(1, 4);
    let bw = width * s;
    let bh = height * s;
    let f = font.scaled(s);
    let row_h = power_menu::row_height_for(font) * s;
    let item_h = row_h.saturating_sub(4 * s);
    let mut buf = vec![0u8; (bw * bh * 4) as usize];
    let mut c = Canvas::new(&mut buf, bw, bh);
    c.clear_transparent();
    c.fill_glass_surface(0, 0, bw, bh, (radius * s) as f32, pal);

    for (idx, item) in POWER_ITEMS.iter().enumerate() {
        let y0 = POWER_PAD * s + idx as u32 * row_h;
        let is_hover = hover == Some(idx);
        if is_hover {
            let bg = if item.danger {
                Rgba::new(pal.danger.r, pal.danger.g, pal.danger.b, 195)
            } else {
                pal.accent_soft
            };
            c.fill_rounded_rect(
                (6 * s) as i32,
                y0 as i32,
                bw.saturating_sub(12 * s),
                item_h,
                (7 * s) as f32,
                bg,
            );
        }
        let label = if zh { item.label_zh } else { item.label_en };
        let ink = if is_hover {
            pal.text_on_accent
        } else if item.danger {
            pal.danger
        } else {
            pal.text
        };
        let shaped = shape_elided(fonts, label, f.body_px, bw.saturating_sub(28 * s));
        let ty = y0 as i32 + ((item_h.saturating_sub(shaped.height_px)) / 2) as i32;
        c.draw_shaped((16 * s) as i32, ty, &shaped, ink);
    }
    buf
}
