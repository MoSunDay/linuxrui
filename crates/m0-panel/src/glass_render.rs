//! Frosted-glass CJK software renderer for `m0-panel` and all its popups.
//!
//! Renders premultiplied `Argb8888` frames (supporting integer HiDPI `scale`
//! 1..=4 for razor-sharp rendering on fractional-scale Wayland outputs) using
//! `glass-ui`'s SDF rounded surfaces, unified [`FontScale`] metrics, `text-core`
//! Noto CJK/Latin font shaping, and freedesktop icons.

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, FontScale};
use glass_ui::icons::{resize_icon, IconCache, RgbaIcon};
use glass_ui::palette::{GlassPalette, Rgba};
use glass_ui::sysinfo::{NetStatus, SysStatus};
use text_core::FontStack;

use crate::sni::TrayEntry;
use crate::sni_attention::app_identifiers_match;
use crate::sni_icon::is_icon_blank;
use crate::sni_model::SniStatus;
use crate::tasklist::TaskItem;

pub use crate::glass_popups::{
    glass_menu_row_at, glass_menu_size, glass_notify_action_at, glass_notify_size,
    paint_glass_menu, paint_glass_notify, paint_glass_power_menu,
};

/// Horizontal hit-box target on the panel bar (logical coordinates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarHit {
    Launcher,
    Task { id: u64 },
    Tray { index: usize, x: u32 },
    SysLoad,
    Volume,
    Network,
    Battery,
    NotifyBell,
    Clock,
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
    notify_unread: usize,
    notify_dnd: bool,
    hover_x: Option<u32>,
    zh: bool,
    popup_above: bool,
    tray_blink_on: bool,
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
    // Smooth borderless frosted-glass bar (no white top/bottom edge lines).
    let _ = popup_above;
    c.fill_glass_bar(0, 0, bw, bh, pal);

    let f = font.scaled(s);
    // Unified primary bar text size shared across Clock, Apps, Battery/Brightness,
    // Volume %, CPU/MEM %, and Window Tabs for visual alignment.
    let bar_text_px = f.body_px;
    let bar_pad_x = 10 * s;
    let pill_gap = 6 * s;
    let pill_pad_x = 10 * s;
    let icon_sz = font.body_px.clamp(14, 22) * s;
    let pill_h = height
        .saturating_sub(8)
        .max(font.body_px + 8)
        .min(height.saturating_sub(2))
        * s;
    let pill_y = ((bh.saturating_sub(pill_h)) / 2) as i32;
    let pill_r = (pill_h as f32 * 0.28).min(9.0 * s as f32);
    let hovered = |x: u32, w: u32| {
        hover_x.is_some_and(|hx| {
            let lx = x / s;
            let lw = w.div_ceil(s);
            hx >= lx && hx < lx + lw
        })
    };

    // ------------------------------------------------------------------
    // 1. Left: Apps launcher pill
    // ------------------------------------------------------------------
    let apps_label = if zh { "应用" } else { "Apps" };
    let apps_shaped = fonts.shape(apps_label, bar_text_px);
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
    // 2. Right-to-left: Power, Clock, Bell, Battery, Network, Volume, SysLoad, Tray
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

    // Clock pill (clickable -> Calendar popover)
    let clock_shaped = fonts.shape(clock, bar_text_px);
    let clock_w = clock_shaped.width_px + pill_pad_x * 2;
    if right_cursor > left_start + clock_w {
        right_cursor -= clock_w;
        let bg = if hovered(right_cursor, clock_w) {
            pal.pill_hover
        } else {
            pal.pill_bg
        };
        c.fill_rounded_rect(
            right_cursor as i32,
            pill_y,
            clock_w,
            pill_h,
            pill_r,
            bg,
        );
        let cy = pill_y + ((pill_h.saturating_sub(clock_shaped.height_px)) / 2) as i32;
        c.draw_shaped(
            (right_cursor + pill_pad_x) as i32,
            cy,
            &clock_shaped,
            pal.text,
        );
        zones.push(BarZone {
            x: right_cursor / s,
            w: clock_w.div_ceil(s),
            hit: BarHit::Clock,
        });
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // Notification Center & DND bell pill
    let bell_badge = if notify_unread > 0 {
        Some(fonts.shape(&notify_unread.to_string(), f.small_px))
    } else {
        None
    };
    let bell_w = match &bell_badge {
        Some(sh) => pill_pad_x + icon_sz + 4 * s + sh.width_px + pill_pad_x,
        None => pill_h.max(30 * s),
    };
    if right_cursor > left_start + bell_w {
        right_cursor -= bell_w;
        let bg = if hovered(right_cursor, bell_w) {
            pal.pill_hover
        } else {
            pal.pill_bg
        };
        c.fill_rounded_rect(right_cursor as i32, pill_y, bell_w, pill_h, pill_r, bg);
        let ix = if bell_badge.is_some() {
            (right_cursor + pill_pad_x) as i32
        } else {
            right_cursor as i32 + ((bell_w.saturating_sub(icon_sz)) / 2) as i32
        };
        let bell_ink = if notify_dnd {
            pal.warning
        } else if notify_unread > 0 {
            pal.accent
        } else {
            pal.text
        };
        c.draw_bell_icon(ix, icon_y, icon_sz, notify_dnd, bell_ink);
        if let Some(sh) = &bell_badge {
            let ty = pill_y + ((pill_h.saturating_sub(sh.height_px)) / 2) as i32;
            c.draw_shaped(ix + (icon_sz + 4 * s) as i32, ty, sh, pal.accent);
        }
        zones.push(BarZone {
            x: right_cursor / s,
            w: bell_w.div_ceil(s),
            hit: BarHit::NotifyBell,
        });
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // Battery / Brightness pill (click -> Brightness & Display popover; scroll -> brightness +/-5%)
    if let Some(bat) = sys.battery {
        let bat_text = if bat.charging {
            format!("+{}%", bat.percent)
        } else {
            format!("{}%", bat.percent)
        };
        let shaped = fonts.shape(&bat_text, bar_text_px);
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
            let bg = if hovered(right_cursor, bat_w) {
                pal.pill_hover
            } else {
                pal.pill_bg
            };
            c.fill_rounded_rect(
                right_cursor as i32,
                pill_y,
                bat_w,
                pill_h,
                pill_r,
                bg,
            );
            let ty = pill_y + ((pill_h.saturating_sub(shaped.height_px)) / 2) as i32;
            c.draw_shaped((right_cursor + pill_pad_x) as i32, ty, &shaped, color);
            zones.push(BarZone {
                x: right_cursor / s,
                w: bat_w.div_ceil(s),
                hit: BarHit::Battery,
            });
            right_cursor = right_cursor.saturating_sub(pill_gap);
        }
    } else if let Some(br) = sys.brightness {
        let br_text = format!("{br}%");
        let shaped = fonts.shape(&br_text, bar_text_px);
        let br_w = pill_pad_x + icon_sz + 5 * s + shaped.width_px + pill_pad_x;
        if right_cursor > left_start + br_w {
            right_cursor -= br_w;
            let bg = if hovered(right_cursor, br_w) {
                pal.pill_hover
            } else {
                pal.pill_bg
            };
            c.fill_rounded_rect(right_cursor as i32, pill_y, br_w, pill_h, pill_r, bg);
            let ix = (right_cursor + pill_pad_x) as i32;
            c.draw_sun_icon(ix, icon_y, icon_sz, pal.accent);
            let ty = pill_y + ((pill_h.saturating_sub(shaped.height_px)) / 2) as i32;
            c.draw_shaped(ix + (icon_sz + 5 * s) as i32, ty, &shaped, pal.text);
            zones.push(BarZone {
                x: right_cursor / s,
                w: br_w.div_ceil(s),
                hit: BarHit::Battery,
            });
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
        Some(fonts.shape(&vol_label, bar_text_px))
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
            let vol_col = if vol_muted { pal.text_muted } else { pal.text };
            c.draw_shaped(ix + (icon_sz + 5 * s) as i32, ty, sh, vol_col);
        }
        zones.push(BarZone {
            x: right_cursor / s,
            w: vol_w.div_ceil(s),
            hit: BarHit::Volume,
        });
        right_cursor = right_cursor.saturating_sub(pill_gap);
    }

    // System Load pill (CPU / MEM / NET micro-bars + percentages; click -> System Monitor popover)
    if let Some(load) = sys.load {
        let load_label = format!("CPU {:>2}% · MEM {:>2}%", load.cpu_pct, load.mem_pct);
        let load_sh = fonts.shape(&load_label, bar_text_px);
        let bar_w = 4 * s;
        let bar_gap = 2 * s;
        let bar_h = pill_h.saturating_sub(10 * s).max(12 * s);
        let bars_n: u32 = 3;
        let bars_w = bars_n * bar_w + (bars_n - 1) * bar_gap;
        let load_w = pill_pad_x + bars_w + 6 * s + load_sh.width_px + pill_pad_x;
        if right_cursor > left_start + load_w {
            right_cursor -= load_w;
            let bg = if hovered(right_cursor, load_w) {
                pal.pill_hover
            } else {
                pal.pill_bg
            };
            c.fill_rounded_rect(right_cursor as i32, pill_y, load_w, pill_h, pill_r, bg);
            let bx0 = right_cursor + pill_pad_x;
            let by0 = pill_y + ((pill_h.saturating_sub(bar_h)) / 2) as i32;
            let bar_r = (bar_w as f32 * 0.45).max(1.0);
            let mut draw_bar = |idx: u32, pct: u8, col: Rgba| {
                let bx = (bx0 + idx * (bar_w + bar_gap)) as i32;
                c.fill_rounded_rect(bx, by0, bar_w, bar_h, bar_r, pal.border);
                let fill = ((bar_h as u64 * u64::from(pct.min(100))) / 100)
                    .max(if pct > 0 { (2 * s) as u64 } else { 0 }) as u32;
                if fill > 0 {
                    c.fill_rounded_rect(
                        bx,
                        by0 + (bar_h - fill) as i32,
                        bar_w,
                        fill,
                        bar_r,
                        col,
                    );
                }
            };
            let cpu_col = if load.cpu_pct >= 90 {
                pal.danger
            } else if load.cpu_pct >= 75 {
                pal.warning
            } else {
                pal.accent
            };
            let mem_col = if load.mem_pct >= 90 {
                pal.danger
            } else if load.mem_pct >= 80 {
                pal.warning
            } else {
                pal.success
            };
            let net_col = if pal.surface.r < 128 {
                Rgba::new(56, 189, 248, 255)
            } else {
                Rgba::new(14, 148, 204, 255)
            };
            draw_bar(0, load.cpu_pct, cpu_col);
            draw_bar(1, load.mem_pct, mem_col);
            draw_bar(2, load.net_pct, net_col);
            let text_col = if load.cpu_pct >= 90 || load.mem_pct >= 90 {
                pal.danger
            } else if load.cpu_pct >= 75 || load.mem_pct >= 80 {
                pal.warning
            } else {
                pal.text
            };
            let ty = pill_y + ((pill_h.saturating_sub(load_sh.height_px)) / 2) as i32;
            c.draw_shaped((bx0 + bars_w + 6 * s) as i32, ty, &load_sh, text_col);
            zones.push(BarZone {
                x: right_cursor / s,
                w: load_w.div_ceil(s),
                hit: BarHit::SysLoad,
            });
            right_cursor = right_cursor.saturating_sub(pill_gap);
        }
    }

    // SNI Tray items (placed right-to-left before system load)
    let resolve_tray_icon =
        |icons: &mut IconCache, name: &str, pixmap: &Option<RgbaIcon>| -> Option<RgbaIcon> {
            if !name.is_empty() {
                icons.get(name, icon_sz).cloned()
            } else {
                None
            }
            .or_else(|| pixmap.as_ref().map(|raw| resize_icon(raw, icon_sz)))
        };
    for (idx, item) in tray.iter().enumerate().rev() {
        let base_icon = resolve_tray_icon(icons, &item.icon_name, &item.icon_pixmap);
        let visible_base = if is_icon_blank(&item.icon_name, item.icon_pixmap.as_ref()) {
            resolve_tray_icon(icons, &item.fallback_icon_name, &item.fallback_icon_pixmap)
        } else {
            base_icon.clone()
        };
        let attention_icon =
            resolve_tray_icon(icons, &item.attention_icon_name, &item.attention_icon_pixmap);
        let overlay_icon =
            resolve_tray_icon(icons, &item.overlay_icon_name, &item.overlay_icon_pixmap);
        let needs_attention =
            item.status == SniStatus::NeedsAttention || item.latched_attention;
        let (shown_icon, attention_highlight) = if needs_attention {
            if tray_blink_on {
                (attention_icon.or(visible_base), true)
            } else if attention_icon.is_some() {
                (visible_base, false)
            } else {
                (None, false)
            }
        } else {
            (base_icon, false)
        };
        let icon_slot = shown_icon.is_some() || item.had_icon || needs_attention;
        let (tw, text_opt) = if icon_slot {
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
        } else if attention_highlight {
            pal.accent.with_alpha(58)
        } else {
            pal.pill_bg
        };
        c.fill_rounded_rect(right_cursor as i32, pill_y, tw, pill_h, pill_r, bg);
        if attention_highlight {
            c.stroke_rounded_rect(
                right_cursor as i32,
                pill_y,
                tw,
                pill_h,
                pill_r,
                s as f32,
                pal.accent.with_alpha(180),
            );
        }
        if let Some(ic) = shown_icon {
            let ix = right_cursor as i32 + ((tw.saturating_sub(ic.width)) / 2) as i32;
            let iy = pill_y + ((pill_h.saturating_sub(ic.height)) / 2) as i32;
            c.blit_icon(ix, iy, &ic);
            if let Some(ov) = overlay_icon {
                let ox = right_cursor as i32 + ((tw.saturating_sub(ov.width)) / 2) as i32;
                let oy = pill_y + ((pill_h.saturating_sub(ov.height)) / 2) as i32;
                c.blit_icon(ox, oy, &ov);
            }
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
    // 3. Center-Left: XFCE-style Rectangular Window Buttons (1 per window)
    // ------------------------------------------------------------------
    let user_wins = crate::tasklist::filter_user_windows(tasks);
    let avail_w = right_cursor.saturating_sub(left_start + pill_gap);
    if !user_wins.is_empty() && avail_w >= pill_h {
        let count = user_wins.len() as u32;
        let total_gaps = pill_gap.saturating_mul(count.saturating_sub(1));
        let max_tab_w = 200 * s;
        let min_tab_w = 96 * s;
        let tab_w = (avail_w.saturating_sub(total_gaps) / count)
            .min(max_tab_w)
            .max(min_tab_w.min(avail_w));
        let mut x = left_start;
        let pad_x = 9 * s;
        let gap_x = 6 * s;
        for win in &user_wins {
            if x + tab_w > right_cursor.saturating_sub(pill_gap) {
                break;
            }
            let is_hover = hovered(x, tab_w);
            let win_attention = !win.activated
                && tray.iter().any(|t| {
                    (t.status == SniStatus::NeedsAttention || t.latched_attention)
                        && app_identifiers_match(&[&t.id, &t.label], &[&win.app_id, &win.title])
                });
            let bg = if win.activated {
                pal.pill_active
            } else if is_hover {
                pal.pill_hover
            } else if win_attention && tray_blink_on {
                pal.accent.with_alpha(58)
            } else if win.minimized {
                pal.pill_bg.with_alpha((pal.pill_bg.a / 2).max(16))
            } else {
                pal.pill_bg
            };
            c.fill_rounded_rect(x as i32, pill_y, tab_w, pill_h, pill_r, bg);
            if win.activated {
                c.stroke_rounded_rect(
                    x as i32,
                    pill_y,
                    tab_w,
                    pill_h,
                    pill_r,
                    s as f32,
                    pal.accent.with_alpha(155),
                );
                let bar_w = (tab_w * 42 / 100).clamp(18 * s, 44 * s);
                let bx = x + (tab_w - bar_w) / 2;
                let by = pill_y + pill_h as i32 - (2 * s) as i32;
                c.fill_rounded_rect(bx as i32, by, bar_w, 2 * s, s as f32, pal.accent);
            } else if win_attention && tray_blink_on {
                c.stroke_rounded_rect(
                    x as i32,
                    pill_y,
                    tab_w,
                    pill_h,
                    pill_r,
                    s as f32,
                    pal.accent.with_alpha(180),
                );
            }

            let mut text_x = x + pad_x;
            if let Some(ic) = resolve_app_icon(icons, &win.app_id, &win.title, icon_sz) {
                let iy = pill_y + ((pill_h.saturating_sub(ic.height)) / 2) as i32;
                c.blit_icon(text_x as i32, iy, &ic);
                text_x += ic.width + gap_x;
            } else {
                let initial = app_monogram(&win.app_id, &win.title);
                let badge = icon_sz;
                let by = pill_y + ((pill_h.saturating_sub(badge)) / 2) as i32;
                c.fill_rounded_rect(
                    text_x as i32,
                    by,
                    badge,
                    badge,
                    (4 * s) as f32,
                    pal.accent.with_alpha(if win.activated { 95 } else { 55 }),
                );
                let msh = fonts.shape(&initial, f.small_px);
                let mx = text_x as i32 + ((badge.saturating_sub(msh.width_px)) / 2) as i32;
                let my = by + ((badge.saturating_sub(msh.height_px)) / 2) as i32;
                c.draw_shaped(mx, my, &msh, pal.text);
                text_x += badge + gap_x;
            }

            let max_text_w = (x + tab_w).saturating_sub(text_x + pad_x);
            if max_text_w >= 16 * s {
                let label = win.display_label();
                let sh = shape_elided(fonts, label, bar_text_px, max_text_w);
                let ty = pill_y + ((pill_h.saturating_sub(sh.height_px)) / 2) as i32;
                let ink = if win.activated {
                    pal.text
                } else if win.minimized {
                    pal.text_muted.with_alpha(165)
                } else {
                    pal.text.with_alpha(225)
                };
                c.draw_shaped(text_x as i32, ty, &sh, ink);
            }

            zones.push(BarZone {
                x: x / s,
                w: tab_w.div_ceil(s),
                hit: BarHit::Task { id: win.id },
            });
            x += tab_w + pill_gap;
        }
    }

    (buf, zones)
}

fn resolve_app_icon(
    icons: &mut IconCache,
    app_id: &str,
    title: &str,
    icon_sz: u32,
) -> Option<glass_ui::icons::RgbaIcon> {
    let lower = app_id.trim().to_ascii_lowercase();
    let stripped = lower.strip_suffix(".desktop").unwrap_or(&lower);
    let tail = stripped.rsplit('.').next().unwrap_or(stripped);
    let alias = match stripped {
        "terminator-rust" | "alacritty" | "kitty" | "wezterm" | "org.wezfurlong.wezterm"
        | "xconsoler" | "xcbar" | "xterm" => {
            Some("utilities-terminal")
        }
        "foot" => Some("foot"),
        "pcmanfm" | "org.gnome.nautilus" | "nemo" | "thunar" => Some("system-file-manager"),
        "google-chrome" | "google-chrome-stable" | "com.google.chrome" => Some("google-chrome"),
        "firefox_firefox" | "firefox-esr" | "org.mozilla.firefox" => Some("firefox"),
        "dev.zed.zed" | "zed" => Some("zed"),
        "antigravity" | "agy" => Some("antigravity"),
        "wechat" | "wechatappex" => Some("wechat"),
        "copyq" => Some("copyq"),
        "wdisplays" => Some("preferences-desktop-display"),
        "nm-connection-editor" => Some("preferences-system-network"),
        "blueman-manager" => Some("bluetooth"),
        _ => None,
    };
    let mut cands: Vec<&str> = Vec::with_capacity(6);
    if !app_id.trim().is_empty() {
        cands.push(app_id.trim());
    }
    if !stripped.is_empty() {
        cands.push(stripped);
    }
    if !tail.is_empty() && tail != stripped {
        cands.push(tail);
    }
    if let Some(a) = alias {
        cands.push(a);
    }
    if stripped == "foot" {
        cands.push("utilities-terminal");
    }
    if cands.is_empty() && !title.trim().is_empty() {
        cands.push(title.trim());
    }
    for name in cands {
        if let Some(ic) = icons.get(name, icon_sz) {
            return Some(ic.clone());
        }
    }
    None
}

fn app_monogram(app_id: &str, title: &str) -> String {
    let src = if !app_id.trim().is_empty() {
        app_id.trim().rsplit('.').next().unwrap_or(app_id.trim())
    } else {
        title.trim()
    };
    src.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "A".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::fonts::FontScale;
    use glass_ui::palette::GlassPalette;

    fn mk_tray(icon_pixmap: Option<RgbaIcon>, had_icon: bool, status: SniStatus) -> TrayEntry {
        TrayEntry {
            bus_name: "org.kde.StatusNotifierItem-3059-1".into(),
            path: "/StatusNotifierItem".into(),
            id: "wechat".into(),
            label: "wechat".into(),
            status,
            latched_attention: false,
            icon_name: String::new(),
            icon_pixmap: icon_pixmap.clone(),
            fallback_icon_name: String::new(),
            fallback_icon_pixmap: icon_pixmap,
            attention_icon_name: String::new(),
            attention_icon_pixmap: None,
            overlay_icon_name: String::new(),
            overlay_icon_pixmap: None,
            had_icon,
            item_is_menu: false,
            menu: None,
        }
    }

    #[test]
    fn tray_blink_off_empty_icon_preserves_slot_width_and_changes_pixels() {
        let pal = GlassPalette::from_params(config_core::ThemePreference::Dark, 85, true);
        let (fonts, _) = glass_ui::fonts::load_fonts_for_pair("", "");
        let font = FontScale::from_pt(11);
        let mut icons = IconCache::new("hicolor");
        let sys = SysStatus::default();
        let green = RgbaIcon {
            width: 16,
            height: 16,
            rgba: [0x07, 0xc1, 0x60, 0xff].repeat(16 * 16),
        };
        let on_item = [mk_tray(Some(green.clone()), true, SniStatus::Active)];
        let off_item = [mk_tray(None, true, SniStatus::Active)];

        let (px_on, z_on) = paint_glass_bar(
            800, 42, 1, &pal, &fonts, font, &mut icons, &[], &on_item, &sys, "21:20", 0, false,
            None, true, false, true,
        );
        let (px_off, z_off) = paint_glass_bar(
            800, 42, 1, &pal, &fonts, font, &mut icons, &[], &off_item, &sys, "21:20", 0, false,
            None, true, false, true,
        );
        let tray_on = z_on.iter().find(|z| matches!(z.hit, BarHit::Tray { .. })).unwrap();
        let tray_off = z_off.iter().find(|z| matches!(z.hit, BarHit::Tray { .. })).unwrap();
        assert_eq!((tray_on.x, tray_on.w), (tray_off.x, tray_off.w));
        assert_ne!(px_on, px_off);

        let attn = [mk_tray(Some(green), true, SniStatus::NeedsAttention)];
        let (px_a_on, _) = paint_glass_bar(
            800, 42, 1, &pal, &fonts, font, &mut icons, &[], &attn, &sys, "21:20", 0, false,
            None, true, false, true,
        );
        let (px_a_off, _) = paint_glass_bar(
            800, 42, 1, &pal, &fonts, font, &mut icons, &[], &attn, &sys, "21:20", 0, false,
            None, true, false, false,
        );
        assert_ne!(px_a_on, px_a_off);
    }
}
