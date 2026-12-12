//! Frosted-glass CJK software renderers for floating panel popups:
//! DBusMenu, Notification toast cards, and the Session / Power dropdown menu.

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, wrap_lines, FontScale};
use glass_ui::palette::{GlassPalette, Rgba};
use text_core::FontStack;

use crate::menu_model::MenuItem;
use crate::notify_model::{NotifyView, NOTIFY_MAX_BODY_LINES, NOTIFY_W};
use crate::power_menu::{self, POWER_ITEMS, POWER_PAD};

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
    let w = (max_text + 36).clamp(180, 380);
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
