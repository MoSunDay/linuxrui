//! Pure software rasterizer (`Argb8888`) for `m0-settings` frosted-glass frames.

use glass_ui::canvas::Canvas;
use glass_ui::palette::Rgba;

use crate::model::{is_font_row, RowKind};
use crate::view::{
    close_rect, diag_rect, slider_track_x, Frame, HoverState, PAD_X, ROW_H, TITLEBAR_H,
};

/// Rasterize [`Frame`] into a premultiplied `Argb8888` buffer sized
/// `(frame.width * frame.scale) * (frame.height * frame.scale) * 4`.
pub fn paint(frame: &Frame, hover: HoverState, buf: &mut [u8]) {
    let s = frame.scale.clamp(1, 4);
    let bw = frame.width * s;
    let bh = frame.height * s;
    if buf.len() < (bw as usize) * (bh as usize) * 4 {
        return;
    }
    let pal = &frame.palette;
    let mut c = Canvas::new(buf, bw, bh);
    c.clear_transparent();
    c.fill_glass_surface(0, 0, bw, bh, (frame.corner_radius * s) as f32, pal);

    // CSD Titlebar divider
    c.fill_rect(
        (12 * s) as i32,
        (TITLEBAR_H * s) as i32,
        bw.saturating_sub(24 * s),
        s,
        pal.border,
    );

    // Diagnostics pill button
    let (dx, dy, dw, dh) = diag_rect(frame.width);
    c.fill_rounded_rect(
        (dx * s) as i32,
        (dy * s) as i32,
        dw * s,
        dh * s,
        (7 * s) as f32,
        if hover.diag {
            pal.pill_hover
        } else {
            pal.pill_bg
        },
    );
    c.draw_shaped(
        frame.diag_btn.x as i32,
        frame.diag_btn.y as i32,
        &frame.diag_btn.shaped,
        frame.diag_btn.color,
    );

    // Close button (`×`)
    let (cx, cy, csz) = close_rect(frame.width);
    let close_bg = if hover.close {
        Rgba::new(pal.danger.r, pal.danger.g, pal.danger.b, 210)
    } else {
        pal.pill_bg
    };
    c.fill_rounded_rect(
        (cx * s) as i32,
        (cy * s) as i32,
        csz * s,
        csz * s,
        (csz * s) as f32 * 0.5,
        close_bg,
    );
    c.draw_close_icon(
        (cx * s) as i32,
        (cy * s) as i32,
        csz * s,
        if hover.close {
            pal.text_on_accent
        } else {
            pal.text_muted
        },
    );

    // Grouped Fonts section card (enclosing Interface / CJK / Monospace / Global Size)
    if let Some((gx, gy, gw, gh)) = frame.font_card {
        let card_r = (11 * s) as f32;
        c.fill_rounded_rect(
            (gx * s) as i32,
            (gy * s) as i32,
            gw * s,
            gh * s,
            card_r,
            pal.surface_elevated,
        );
        c.stroke_rounded_rect(
            (gx * s) as i32,
            (gy * s) as i32,
            gw * s,
            gh * s,
            card_r,
            s as f32,
            pal.border,
        );
    }

    // Rows
    for row in &frame.rows {
        let in_font_card = row.kind.is_some_and(is_font_row);
        let inset = if in_font_card { 6 } else { 0 };
        let row_x = ((PAD_X + inset) * s) as i32;
        let row_w = bw.saturating_sub((PAD_X + inset) * 2 * s);
        let row_h = ROW_H.saturating_sub(4) * s;
        let row_y = row.y as i32 + (2 * s) as i32;
        let is_hover = hover.row == Some(row.index);
        let is_save = row.kind == Some(RowKind::Save);

        if is_save {
            let bg = if row.focused || is_hover {
                pal.accent_soft
            } else {
                pal.pill_active
            };
            c.fill_rounded_rect(row_x, row_y, row_w, row_h, (9 * s) as f32, bg);
            c.stroke_rounded_rect(
                row_x,
                row_y,
                row_w,
                row_h,
                (9 * s) as f32,
                s as f32,
                pal.accent.with_alpha(150),
            );
        } else if row.focused {
            c.fill_rounded_rect(row_x, row_y, row_w, row_h, (9 * s) as f32, pal.pill_active);
            c.fill_rounded_rect(
                row_x + (2 * s) as i32,
                row_y + (6 * s) as i32,
                3 * s,
                row_h.saturating_sub(12 * s),
                1.5 * s as f32,
                pal.accent,
            );
        } else if is_hover {
            c.fill_rounded_rect(row_x, row_y, row_w, row_h, (9 * s) as f32, pal.pill_hover);
        } else if row.kind.is_some() {
            c.fill_rounded_rect(row_x, row_y, row_w, row_h, (9 * s) as f32, pal.pill_bg);
        }

        // Visual slider track + draggable thumb for numeric rows
        // (Frosted glass opacity / Corner radius / Global font size / Panel height)
        if let Some(ratio) = row.slider {
            let (tx_l, tw_l) = slider_track_x(frame.width, in_font_card);
            let track_x = (tx_l * s) as i32;
            let track_w = tw_l * s;
            let track_h = 6 * s;
            let track_y = row_y + ((row_h.saturating_sub(track_h)) / 2) as i32;
            c.fill_rounded_rect(
                track_x,
                track_y,
                track_w,
                track_h,
                (3 * s) as f32,
                pal.pill_bg,
            );
            let fill_w = ((track_w as f32) * ratio).round().max((6 * s) as f32) as u32;
            c.fill_rounded_rect(
                track_x,
                track_y,
                fill_w.min(track_w),
                track_h,
                (3 * s) as f32,
                pal.accent,
            );
            let thumb_d = 12 * s;
            let thumb_cx = track_x + ((track_w as f32) * ratio).round() as i32;
            let thumb_x = thumb_cx - (thumb_d / 2) as i32;
            let thumb_y = row_y + ((row_h.saturating_sub(thumb_d)) / 2) as i32;
            c.fill_rounded_rect(
                thumb_x,
                thumb_y,
                thumb_d,
                thumb_d,
                (thumb_d as f32) * 0.5,
                pal.text_on_accent,
            );
            c.stroke_rounded_rect(
                thumb_x,
                thumb_y,
                thumb_d,
                thumb_d,
                (thumb_d as f32) * 0.5,
                (1.5 * s as f32).max(1.0),
                pal.accent,
            );
        }
    }

    // Draw all text runs cleanly on top.
    for line in frame
        .rows
        .iter()
        .flat_map(|r| [Some(&r.label), r.value.as_ref()].into_iter().flatten())
        .chain(
            [
                Some(&frame.header),
                frame.font_card_title.as_ref(),
                frame.font_card_sample.as_ref(),
                Some(&frame.footer),
                frame.flash.as_ref(),
            ]
            .into_iter()
            .flatten(),
        )
    {
        c.draw_shaped(line.x as i32, line.y as i32, &line.shaped, line.color);
    }
}
