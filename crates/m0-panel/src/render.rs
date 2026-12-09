//! Pure software rendering for the m0-panel bar.
//!
//! Everything here is side-effect free: `paint` builds the pixel buffer for a
//! panel frame from (width, height, palette, label, clock), and the 5x7
//! bitmap font is a plain lookup table. The Wayland-facing code only feeds in
//! measurements and uploads the returned bytes. Colors come from the
//! caller's [`Palette`] (see `theme.rs`), never from constants here.

use crate::theme::Palette;

/// Thickness of the accent strip along the panel bottom edge.
pub const ACCENT_ROWS: u32 = 3;
/// Horizontal padding around panel text, in pixels.
pub const PAD: u32 = 12;
/// Inner horizontal padding of a tasklist chip (T4.2).
pub const CHIP_PAD: u32 = 8;
/// Gap between the label, chips and the clock zone.
pub const CHIP_GAP: u32 = 16;
/// Thickness of the accent underline marking the activated chip.
pub const CHIP_ACTIVE_ROWS: u32 = 2;
/// Glyph render scale (bitmap font is 5x7).
pub const SCALE: u32 = 2;

/// Classic 5x7 bitmap font subset: digits, uppercase letters, and the few
/// punctuation marks the panel labels need. Rows are 5-bit values, MSB left.
const fn glyph(ch: char) -> Option<&'static [u8; 7]> {
    Some(match ch {
        '0' => &[0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => &[0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => &[0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => &[0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
        '4' => &[0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => &[0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => &[0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => &[0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => &[0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => &[0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => &[0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => &[0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => &[0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => &[0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => &[0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => &[0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => &[0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => &[0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => &[0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => &[0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => &[0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => &[0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => &[0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => &[0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => &[0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => &[0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => &[0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => &[0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => &[0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => &[0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => &[0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => &[0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => &[0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => &[0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => &[0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => &[0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        ':' => &[0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x00],
        '.' => &[0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        '-' => &[0x00, 0x00, 0x00, 0x0E, 0x00, 0x00, 0x00],
        '/' => &[0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10],
        ' ' => &[0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => return None,
    })
}

/// Rendered width of `text` in pixels (glyphs + 1px tracking), or `None` when
/// the string contains characters the subset font cannot draw.
pub fn text_width(text: &str, scale: u32) -> Option<u32> {
    if text.is_empty() {
        return Some(0);
    }
    let mut w = 0u32;
    for ch in text.chars() {
        glyph(ch)?;
        w += (5 + 1) * scale;
    }
    // No tracking after the final glyph.
    Some(w - scale)
}

/// Paint one scaled glyph into the buffer. Returns without drawing when any
/// coordinate falls outside the buffer.
#[allow(clippy::too_many_arguments)]
fn draw_glyph(
    buf: &mut [u8],
    width: u32,
    height: u32,
    ch: char,
    x0: u32,
    y0: u32,
    scale: u32,
    rgb: [u8; 3],
) {
    let rows = match glyph(ch) {
        Some(rows) => rows,
        None => return,
    };
    for (ry, row) in rows.iter().enumerate() {
        for rx in 0..5u32 {
            if row & (1 << (4 - rx)) == 0 {
                continue;
            }
            for dy in 0..scale {
                for dx in 0..scale {
                    let x = x0 + rx * scale + dx;
                    let y = y0 + ry as u32 * scale + dy;
                    if x >= width || y >= height {
                        continue;
                    }
                    let off = ((y * width + x) * 4) as usize;
                    if off + 2 < buf.len() {
                        buf[off] = rgb[2];
                        buf[off + 1] = rgb[1];
                        buf[off + 2] = rgb[0];
                    }
                }
            }
        }
    }
}

/// Paint `text` left-aligned at (x0, y0). Silently skips unsupported glyphs.
#[allow(clippy::too_many_arguments)]
fn draw_text(
    buf: &mut [u8],
    width: u32,
    height: u32,
    text: &str,
    x0: u32,
    y0: u32,
    scale: u32,
    rgb: [u8; 3],
) {
    let mut x = x0;
    for ch in text.chars() {
        draw_glyph(buf, width, height, ch, x, y0, scale, rgb);
        x += (5 + 1) * scale;
    }
}

/// Tasklist zone: (x, width, activated) per chip that fits between the
/// label and the clock; chips that do not fit are dropped, never
/// overflowed into the clock (geometry acceptance, T4.2).
pub fn chip_layout(
    width: u32,
    label: &str,
    clock: &str,
    chips: &[(String, bool)],
) -> Option<Vec<(u32, u32, bool)>> {
    place_chips(width, label, clock, chips).map(|row| row.rects)
}

/// One laid-out chip row: placements plus the x where a following chip
/// would start (the tray zone resumes there, T4.3).
struct ChipRow {
    rects: Vec<(u32, u32, bool)>,
    next_x: u32,
}

fn place_chips(width: u32, label: &str, clock: &str, chips: &[(String, bool)]) -> Option<ChipRow> {
    let (_, clock_x, _) = layout(width, label, clock)?;
    let label_w = text_width(label, SCALE)?;
    let mut x = PAD + label_w + CHIP_GAP;
    let limit = clock_x.saturating_sub(CHIP_GAP);
    let mut rects = Vec::new();
    for (text, active) in chips {
        let w = text_width(text, SCALE)? + 2 * CHIP_PAD;
        if x + w > limit {
            break;
        }
        rects.push((x, w, *active));
        x += w + CHIP_GAP;
    }
    Some(ChipRow { rects, next_x: x })
}

/// Tray zone (T4.3): SNI chips continue the same row after the tasklist
/// chips and stop before the clock, with the same drop-not-overflow
/// rule. Unrenderable labels (non-Latin ids) are skipped individually.
pub fn tray_layout(
    width: u32,
    label: &str,
    clock: &str,
    chips: &[(String, bool)],
    tray: &[String],
) -> Vec<(u32, u32)> {
    let Some(row) = place_chips(width, label, clock, chips) else {
        return Vec::new();
    };
    let Some((_, clock_x, _)) = layout(width, label, clock) else {
        return Vec::new();
    };
    let limit = clock_x.saturating_sub(CHIP_GAP);
    let mut x = row.next_x;
    let mut rects = Vec::new();
    for text in tray {
        let Some(w) = text_width(text, SCALE).map(|w| w + 2 * CHIP_PAD) else {
            continue;
        };
        if x + w > limit {
            break;
        }
        rects.push((x, w));
        x += w + CHIP_GAP;
    }
    rects
}

/// Whether a chip label can render at all in the 5x7 font subset
/// (unrenderable labels are skipped by `tray_layout`, T4.4 hit
/// testing pre-filters with the same rule so indexes stay aligned).
pub fn chip_renderable(text: &str) -> bool {
    text_width(text, SCALE).is_some()
}

/// Hit-test a bar-local x against the tray chips (T4.4): the chip the
/// click landed on, as (index-into-tray, x, width). Y is ignored: the
/// bar is one chip row tall. Survivors of `tray_layout` are a prefix
/// of the input, so the index addresses the caller's tray slice too.
pub fn tray_chip_at(
    width: u32,
    label: &str,
    clock: &str,
    chips: &[(String, bool)],
    tray: &[String],
    x: u32,
) -> Option<(usize, u32, u32)> {
    let rects = tray_layout(width, label, clock, chips, tray);
    let i = rects
        .iter()
        .position(|(cx, cw)| x >= *cx && x < *cw + *cx)?;
    Some((i, rects[i].0, rects[i].1))
}

/// Text layout inside the panel: label on the left, clock on the right.
/// Returns `None` when the panel is too narrow for both.
pub fn layout(width: u32, label: &str, clock: &str) -> Option<(u32, u32, u32)> {
    let label_w = text_width(label, SCALE)?;
    let clock_w = text_width(clock, SCALE)?;
    let total = label_w + clock_w + 3 * PAD;
    if total > width {
        return None;
    }
    Some((PAD, width - PAD - clock_w, total))
}

/// Vertical text position: 5x7 glyph box centered in `height`.
pub fn text_top(height: u32) -> u32 {
    height.saturating_sub(7 * SCALE) / 2
}

/// Render a full panel frame as XRGB8888 (little-endian) bytes. Chips
/// (T4.2) render between the label and the clock: DIM text, TEXT ink plus
/// an ACCENT underline for the activated one. Tray chips (T4.3) continue
/// the row in ACCENT ink so pixel audits can tell them from tasklist
/// chips without reading layout coordinates.
pub fn paint(
    width: u32,
    height: u32,
    palette: &Palette,
    label: &str,
    clock: &str,
    chips: &[(String, bool)],
    tray: &[String],
) -> Vec<u8> {
    let mut buf = vec![0u8; (width * height * 4) as usize];
    // Background fill.
    for px in buf.as_chunks_mut::<4>().0 {
        px[0] = palette.bg[2];
        px[1] = palette.bg[1];
        px[2] = palette.bg[0];
    }
    // Accent strip along the bottom edge.
    for y in height.saturating_sub(ACCENT_ROWS)..height {
        for x in 0..width {
            let off = ((y * width + x) * 4) as usize;
            buf[off] = palette.accent[2];
            buf[off + 1] = palette.accent[1];
            buf[off + 2] = palette.accent[0];
        }
    }
    if let Some((label_x, clock_x, _)) = layout(width, label, clock) {
        let y = text_top(height);
        draw_text(
            &mut buf,
            width,
            height,
            label,
            label_x,
            y,
            SCALE,
            palette.text,
        );
        draw_text(
            &mut buf,
            width,
            height,
            clock,
            clock_x,
            y,
            SCALE,
            palette.dim,
        );
        // Tasklist chips (T4.2): underline sits just above the accent strip.
        if let Some(placed) = chip_layout(width, label, clock, chips) {
            let under_top = height
                .saturating_sub(ACCENT_ROWS + 1)
                .saturating_sub(CHIP_ACTIVE_ROWS);
            for ((text, active), &(x, w, is_active)) in chips.iter().zip(placed.iter()) {
                let ink = if *active { palette.text } else { palette.dim };
                draw_text(&mut buf, width, height, text, x + CHIP_PAD, y, SCALE, ink);
                if is_active {
                    for uy in under_top..under_top + CHIP_ACTIVE_ROWS {
                        for ux in x..x + w {
                            let off = ((uy * width + ux) * 4) as usize;
                            if off + 2 < buf.len() {
                                buf[off] = palette.accent[2];
                                buf[off + 1] = palette.accent[1];
                                buf[off + 2] = palette.accent[0];
                            }
                        }
                    }
                }
            }
        }
        // Tray chips (T4.3): same row, ACCENT ink, no underline.
        for (text, &(tx, _)) in tray
            .iter()
            .zip(tray_layout(width, label, clock, chips, tray).iter())
        {
            draw_text(
                &mut buf,
                width,
                height,
                text,
                tx + CHIP_PAD,
                y,
                SCALE,
                palette.accent,
            );
        }
    }
    buf
}

fn fill(buf: &mut [u8], width: u32, height: u32, rgb: [u8; 3]) {
    for y in 0..height {
        for x in 0..width {
            let off = ((y * width + x) * 4) as usize;
            if off + 2 < buf.len() {
                buf[off] = rgb[2];
                buf[off + 1] = rgb[1];
                buf[off + 2] = rgb[0];
            }
        }
    }
}

fn set(buf: &mut [u8], width: u32, x: u32, y: u32, rgb: [u8; 3]) {
    let off = ((y * width + x) * 4) as usize;
    if off + 2 < buf.len() {
        buf[off] = rgb[2];
        buf[off + 1] = rgb[1];
        buf[off + 2] = rgb[0];
    }
}

/// Render the tray-menu popup (T4.4): BG panel with an ACCENT border,
/// one text row per DBusMenu item; the hovered enabled row gets an
/// ACCENT band, disabled rows use DIM ink.
pub fn menu_paint(
    width: u32,
    height: u32,
    palette: &Palette,
    items: &[MenuItem],
    hover: Option<usize>,
) -> Vec<u8> {
    use crate::menu_model::{MENU_PAD_H, MENU_PAD_V, MENU_ROW_H, MENU_SCALE};
    let mut buf = vec![0u8; (width * height * 4) as usize];
    fill(&mut buf, width, height, palette.bg);
    // Border: 1px ACCENT outline so audits can find the popup.
    for x in 0..width {
        for y in 0..height {
            if x == 0 || y == 0 || x == width - 1 || y == height - 1 {
                set(&mut buf, width, x, y, palette.accent);
            }
        }
    }
    for (row, item) in items.iter().enumerate() {
        let y0 = MENU_PAD_V + row as u32 * MENU_ROW_H;
        if hover == Some(row) && item.enabled {
            for y in y0..y0 + MENU_ROW_H {
                for x in 1..width - 1 {
                    set(&mut buf, width, x, y, palette.accent);
                }
            }
        }
        let ink = if item.enabled {
            palette.text
        } else {
            palette.dim
        };
        let text_top = y0 + (MENU_ROW_H - 7 * MENU_SCALE) / 2;
        draw_text(
            &mut buf,
            width,
            height,
            &item.label,
            MENU_PAD_H,
            text_top,
            MENU_SCALE,
            ink,
        );
    }
    buf
}

/// Greedy word-wrap for the notification body (bounded by the caller's
/// line cap). Lines are slices of `text`; a word wider than the popup
/// sits alone and clips at the buffer bounds.
fn wrap_words(text: &str, max_w: u32, scale: u32) -> Vec<&str> {
    let mut lines: Vec<&str> = Vec::new();
    let mut current: &str = "";
    for word in text.split_whitespace() {
        if current.is_empty() {
            current = word;
            continue;
        }
        // Candidate spans from the start of `current` to the end of
        // `word` in the original text (original spacing included), so
        // the measured width matches what a drawn slice would occupy.
        let span_start = current.as_ptr() as usize;
        let span_end = word.as_ptr() as usize + word.len();
        let candidate =
            &text[span_start - text.as_ptr() as usize..span_end - text.as_ptr() as usize];
        if text_width(candidate, scale).unwrap_or(u32::MAX) <= max_w {
            current = candidate;
        } else {
            lines.push(current);
            current = word;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Layout math shared by `notify_size`, `notify_paint` and the popup
/// hit-testing: (height, body_lines, actions_y0).
pub fn notify_layout(view: &NotifyView) -> (u32, u32, u32) {
    let body_w = NOTIFY_W - 2 * NOTIFY_PAD_H;
    let lines = wrap_words(&view.body, body_w, 2)
        .len()
        .min(NOTIFY_MAX_BODY_LINES as usize) as u32;
    let actions_y0 =
        NOTIFY_PAD_V + NOTIFY_SUMMARY_H + NOTIFY_GAP + lines * NOTIFY_BODY_LINE_H + NOTIFY_GAP;
    let height = actions_y0 + view.actions.len() as u32 * NOTIFY_ACTION_H + NOTIFY_PAD_V;
    (
        height.max(NOTIFY_SUMMARY_H + 2 * NOTIFY_PAD_V),
        lines,
        actions_y0,
    )
}

/// Popup size for a notification snapshot (fixed width, bounded height).
pub fn notify_size(view: &NotifyView) -> (u32, u32) {
    (NOTIFY_W, notify_layout(view).0)
}

/// Which action row a popup-local y belongs to (None = dismiss zone).
pub fn notify_action_at(view: &NotifyView, y: f64) -> Option<usize> {
    let (_, _, actions_y0) = notify_layout(view);
    if y < actions_y0 as f64 {
        return None;
    }
    let row = ((y - actions_y0 as f64) / NOTIFY_ACTION_H as f64) as u32;
    if row < view.actions.len() as u32 {
        Some(row as usize)
    } else {
        None
    }
}

/// Render the notification popup (T4.5): BG card with a 1px ACCENT
/// border, summary in TEXT at scale 3, body lines in TEXT at scale 2,
/// action rows DIM with an ACCENT band when hovered.
pub fn notify_paint(
    width: u32,
    height: u32,
    palette: &Palette,
    view: &NotifyView,
    hover: Option<usize>,
) -> Vec<u8> {
    let mut buf = vec![0u8; (width * height * 4) as usize];
    fill(&mut buf, width, height, palette.bg);
    for x in 0..width {
        for y in 0..height {
            if x == 0 || y == 0 || x == width - 1 || y == height - 1 {
                set(&mut buf, width, x, y, palette.accent);
            }
        }
    }
    draw_text(
        &mut buf,
        width,
        height,
        &view.summary,
        NOTIFY_PAD_H,
        NOTIFY_PAD_V,
        3,
        palette.text,
    );
    let (_, _, actions_y0) = notify_layout(view);
    let body_w = NOTIFY_W - 2 * NOTIFY_PAD_H;
    for (i, line) in wrap_words(&view.body, body_w, 2)
        .iter()
        .take(NOTIFY_MAX_BODY_LINES as usize)
        .enumerate()
    {
        draw_text(
            &mut buf,
            width,
            height,
            line,
            NOTIFY_PAD_H,
            NOTIFY_PAD_V + NOTIFY_SUMMARY_H + NOTIFY_GAP + i as u32 * NOTIFY_BODY_LINE_H,
            2,
            palette.text,
        );
    }
    for (row, (_, label)) in view.actions.iter().enumerate() {
        let y0 = actions_y0 + row as u32 * NOTIFY_ACTION_H;
        if hover == Some(row) {
            for y in y0..y0 + NOTIFY_ACTION_H {
                for x in 1..width - 1 {
                    set(&mut buf, width, x, y, palette.accent);
                }
            }
        }
        let ink = if hover == Some(row) {
            palette.text
        } else {
            palette.dim
        };
        let text_top = y0 + (NOTIFY_ACTION_H - 7 * 2) / 2;
        draw_text(
            &mut buf,
            width,
            height,
            label,
            NOTIFY_PAD_H,
            text_top,
            2,
            ink,
        );
    }
    buf
}

/// Wall clock text for the bar. 24h: "HH:MM:SS UTC" (host runs UTC,
/// m0-prototype convention). 12h (`clock.hour12`, schema v2): "H:MM AM/PM",
/// mapping 0 -> "12:xx AM" and 12 -> "12:xx PM", no leading zero.
pub fn clock_text(unix_secs: u64, hour12: bool) -> String {
    let rem = unix_secs % 86_400;
    let (h, m, s) = (rem / 3_600, (rem % 3_600) / 60, rem % 60);
    if !hour12 {
        return format!("{h:02}:{m:02}:{s:02} UTC");
    }
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    format!("{h12}:{m:02} {}", if h >= 12 { "PM" } else { "AM" })
}

use crate::menu_model::MenuItem;
use crate::notify_model::{
    NotifyView, NOTIFY_ACTION_H, NOTIFY_BODY_LINE_H, NOTIFY_GAP, NOTIFY_MAX_BODY_LINES,
    NOTIFY_PAD_H, NOTIFY_PAD_V, NOTIFY_SUMMARY_H, NOTIFY_W,
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The shipped dark chrome; render tests assert against its tokens.
    fn dark() -> Palette {
        crate::theme::from_preference(config_core::ThemePreference::Dark)
    }

    fn px(buf: &[u8], width: u32, x: u32, y: u32) -> [u8; 3] {
        let off = ((y * width + x) * 4) as usize;
        [buf[off + 2], buf[off + 1], buf[off]] // back to RGB
    }

    #[test]
    fn layout_places_label_left_and_clock_right() {
        let (label_x, clock_x, total) = layout(1280, "APPLICATIONS", "12:00:00 UTC").unwrap();
        assert_eq!(label_x, PAD);
        let clock_w = text_width("12:00:00 UTC", SCALE).unwrap();
        assert_eq!(clock_x, 1280 - PAD - clock_w);
        assert!(total <= 1280);
    }

    #[test]
    fn layout_rejects_panels_that_cannot_fit_both_texts() {
        assert!(layout(120, "APPLICATIONS", "12:00:00 UTC").is_none());
    }

    #[test]
    fn paint_fills_background_accent_and_text() {
        let (w, h) = (1280u32, 42u32);
        let pal = dark();
        let buf = paint(w, h, &pal, "M0 PANEL", "03:04:05 UTC", &[], &[]);
        // Background in an untouched region.
        assert_eq!(px(&buf, w, 640, 0), pal.bg);
        // Accent strip on the bottom row, background just above it.
        assert_eq!(px(&buf, w, 640, h - 1), pal.accent);
        assert_eq!(px(&buf, w, 640, h - ACCENT_ROWS - 1), pal.bg);
        // A '0' glyph at scale 2 has ink at the left edge of the clock box.
        let (_, clock_x, _) = layout(w, "M0 PANEL", "03:04:05 UTC").unwrap();
        let found_text = (0..w).any(|x| px(&buf, w, x, text_top(h)) == pal.text);
        assert!(found_text, "text ink expected somewhere on the panel");
        // The clock is drawn in DIM; its first glyph pixel sits at clock_x+2.
        assert_eq!(px(&buf, w, clock_x + 2, text_top(h)), pal.dim);
    }

    #[test]
    fn paint_on_narrow_panels_still_draws_chrome() {
        let (w, h) = (40u32, 42u32);
        let pal = dark();
        let buf = paint(w, h, &pal, "APPLICATIONS", "12:00:00 UTC", &[], &[]);
        assert_eq!(px(&buf, w, 20, 5), pal.bg);
        assert_eq!(px(&buf, w, 20, h - 1), pal.accent);
    }

    #[test]
    fn paint_respects_the_supplied_palette() {
        // T5.1: the same paint path must draw the light chrome when the
        // caller passes the light palette (theme threading end-to-end).
        let (w, h) = (256u32, 42u32);
        let light = crate::theme::from_preference(config_core::ThemePreference::Light);
        let buf = paint(w, h, &light, "M0", "03:04:05 UTC", &[], &[]);
        assert_eq!(px(&buf, w, w / 2, 0), light.bg);
        assert_eq!(px(&buf, w, w / 2, h - 1), light.accent);
        assert_ne!(px(&buf, w, w / 2, 0), dark().bg);
    }

    #[test]
    fn chips_layout_places_between_label_and_clock() {
        let chips = vec![
            ("TERMINAL".to_string(), false),
            ("EDITOR".to_string(), true),
        ];
        let placed = chip_layout(1280, "APPLICATIONS", "12:00:00 UTC", &chips).unwrap();
        assert_eq!(placed.len(), 2);
        assert!(placed[0].0 > PAD);
        let (_, clock_x, _) = layout(1280, "APPLICATIONS", "12:00:00 UTC").unwrap();
        assert!(placed[0].0 + placed[0].1 < clock_x);
        assert!(placed[1].0 > placed[0].0 + placed[0].1);
        assert!(placed[1].2);
    }

    #[test]
    fn chips_that_do_not_fit_are_dropped_not_overlaid() {
        let chips: Vec<(String, bool)> = (0..30).map(|i| (format!("CHIP{i:02}"), false)).collect();
        let placed = chip_layout(640, "APPLICATIONS", "12:00:00 UTC", &chips).unwrap();
        let (_, clock_x, _) = layout(640, "APPLICATIONS", "12:00:00 UTC").unwrap();
        assert!(!placed.is_empty());
        assert!(placed.len() < chips.len());
        assert!(placed.last().unwrap().0 + placed.last().unwrap().1 <= clock_x);
    }

    #[test]
    fn activated_chip_paints_text_and_accent_underline() {
        let (w, h) = (1280u32, 42u32);
        let chips = vec![("EDITOR".to_string(), true)];
        let pal = dark();
        let buf = paint(w, h, &pal, "APPLICATIONS", "12:00:00 UTC", &chips, &[]);
        let placed = chip_layout(w, "APPLICATIONS", "12:00:00 UTC", &chips).unwrap();
        let (x, cw, _) = placed[0];
        // Chip text ink (TEXT, not DIM) inside the chip box...
        let y = text_top(h);
        let text_ink = (x..x + cw).any(|tx| px(&buf, w, tx, y) == pal.text);
        assert!(text_ink, "activated chip must use TEXT ink");
        // ...and an accent underline directly above the strip.
        // Underline rows sit directly above the accent strip's gap row.
        let strip_top = h - ACCENT_ROWS; // 39 on a 42px bar
        assert_eq!(px(&buf, w, x + CHIP_PAD, strip_top - 1), pal.bg, "gap row");
        assert_eq!(px(&buf, w, x + CHIP_PAD, strip_top - 2), pal.accent);
        assert_eq!(px(&buf, w, x + CHIP_PAD, strip_top - 3), pal.accent);
        assert_eq!(px(&buf, w, x + CHIP_PAD, strip_top - 4), pal.bg, "bounded");
    }

    #[test]
    fn inactive_chip_uses_dim_ink_without_underline() {
        let (w, h) = (1280u32, 42u32);
        let chips = vec![("EDITOR".to_string(), false)];
        let pal = dark();
        let buf = paint(w, h, &pal, "APPLICATIONS", "12:00:00 UTC", &chips, &[]);
        let placed = chip_layout(w, "APPLICATIONS", "12:00:00 UTC", &chips).unwrap();
        let (x, _, _) = placed[0];
        let y = text_top(h);
        assert!((x..x + 100).any(|tx| px(&buf, w, tx, y) == pal.dim));
        let under = h - ACCENT_ROWS - 1;
        assert_eq!(px(&buf, w, x + CHIP_PAD, under), pal.bg, "no underline");
    }

    #[test]
    fn tray_chips_continue_the_row_in_accent_ink() {
        let (w, h) = (1280u32, 42u32);
        let chips = vec![("EDITOR".to_string(), true)];
        let tray = vec!["NET".to_string(), "VOL".to_string()];
        let pal = dark();
        let buf = paint(w, h, &pal, "APPLICATIONS", "12:00:00 UTC", &chips, &tray);
        let placed = tray_layout(w, "APPLICATIONS", "12:00:00 UTC", &chips, &tray);
        assert_eq!(placed.len(), 2);
        let (chip_end, _) = chip_layout(w, "APPLICATIONS", "12:00:00 UTC", &chips)
            .unwrap()
            .last()
            .map(|&(x, cw, _)| (x + cw, ()))
            .unwrap();
        assert!(placed[0].0 > chip_end, "tray starts after tasklist chips");
        let y = text_top(h);
        let (x, _) = placed[0];
        assert!(
            (x..x + 40).any(|tx| px(&buf, w, tx, y) == pal.accent),
            "tray chip must use ACCENT ink"
        );
    }

    #[test]
    fn tray_chips_that_do_not_fit_are_dropped() {
        let tray: Vec<String> = (0..40).map(|i| format!("TR{i:02}")).collect();
        let placed = tray_layout(640, "APPLICATIONS", "12:00:00 UTC", &[], &tray);
        let (_, clock_x, _) = layout(640, "APPLICATIONS", "12:00:00 UTC").unwrap();
        assert!(!placed.is_empty());
        assert!(placed.len() < tray.len());
        assert!(placed.last().unwrap().0 + placed.last().unwrap().1 <= clock_x);
    }

    #[test]
    fn menu_paint_renders_rows_hover_band_and_border() {
        fn item(id: i32, label: &str, enabled: bool) -> crate::menu_model::MenuItem {
            crate::menu_model::MenuItem {
                id,
                label: label.into(),
                enabled,
            }
        }
        let (w, h) = (200u32, 30 * 2 + 16);
        let items = vec![item(1, "OPEN", true), item(2, "NOPE", false)];
        let pal = dark();
        let buf = menu_paint(w, h, &pal, &items, Some(0));
        // Border visible in all four directions.
        assert_eq!(px(&buf, w, 0, 0), pal.accent);
        assert_eq!(px(&buf, w, w - 1, h - 1), pal.accent);
        // Hover band fills row 0 behind the (TEXT) label.
        let band_y = crate::menu_model::MENU_PAD_V + 3;
        assert_eq!(px(&buf, w, w / 2, band_y), pal.accent, "hover band");
        // Row 1 is DIM text on plain background between border columns.
        let row1 = crate::menu_model::MENU_PAD_V + crate::menu_model::MENU_ROW_H + 5;
        assert!(
            (crate::menu_model::MENU_PAD_H..w - 4).any(|x| px(&buf, w, x, row1) == pal.dim),
            "disabled row uses DIM ink"
        );
    }

    #[test]
    fn text_width_counts_tracking_between_glyphs() {
        assert_eq!(text_width("", SCALE), Some(0));
        assert_eq!(text_width("I", SCALE), Some(5 * SCALE));
        assert_eq!(text_width("II", SCALE), Some(11 * SCALE));
        assert_eq!(
            text_width("\u{4e2d}", SCALE),
            None,
            "non-Latin glyph rejected"
        );
    }
    #[test]
    fn tray_chip_at_hits_first_chip_band() {
        let tray = vec!["MOCK".to_string()];
        let hit = |x: u32| tray_chip_at(1280, "APPLICATIONS", "12:00:00 UTC", &[], &tray, x);
        let rects = tray_layout(1280, "APPLICATIONS", "12:00:00 UTC", &[], &tray);
        assert!(!rects.is_empty());
        let (x0, w0) = rects[0];
        assert_eq!(hit(x0 + 2), Some((0, x0, w0)));
        // One past the chip's right edge misses; the gap before it too.
        assert_eq!(hit(x0 + w0), None);
        assert_eq!(hit(x0.saturating_sub(2)), None);
    }
}
#[cfg(test)]
#[path = "render_clock_tests.rs"]
mod clock_tests;
