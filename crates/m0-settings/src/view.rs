//! Frosted-glass `Argb8888` layout + software renderer for `m0-settings`.
//!
//! Renders a translucent rounded glass Control Center window with a CSD titlebar
//! (drag area + Diagnostics pill + Close button), live theme/opacity/blur/radius
//! and unified font-size preview, interactive slider bars, HiDPI buffer scale
//! support (`1..=4`), and full mouse hit-testing.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use glass_ui::canvas::Canvas;
use glass_ui::fonts::{shape_elided, FontScale};
use glass_ui::palette::{GlassPalette, Rgba};
use text_core::{FontStack, ShapedText};

use crate::messages::{t, Lang, MsgId};
use crate::model::{
    DiagRow, Page, RowKind, SettingsModel, FONT_SIZE_UI_MAX, FONT_SIZE_UI_MIN, HEIGHT_UI_MAX,
    HEIGHT_UI_MIN, OPACITY_UI_MAX, OPACITY_UI_MIN, RADIUS_UI_MAX, RADIUS_UI_MIN,
};

/// Window design size, logical px.
pub const WINDOW_W: u32 = 590;
pub const WINDOW_H: u32 = 656;

/// Titlebar and row geometry (logical px).
pub const TITLEBAR_H: u32 = 50;
pub const ROW_H: u32 = 40;
pub const HEADER_Y: u32 = 10;
pub const ROWS_Y0: u32 = 60;
pub const PAD_X: u32 = 18;
pub const VALUE_RIGHT_PAD: u32 = 22;
pub const FOOTER_BOTTOM_PAD: u32 = 34;
pub const FLASH_MS: u64 = 1500;

/// Legacy constants kept for view_tests parity.
#[allow(dead_code)]
pub const FOCUS_BAR_W: u32 = 3;

/// Hit-test target for pointer interaction (logical coordinates).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    TitlebarDrag,
    DiagButton,
    CloseButton,
    Row { index: usize, right_half: bool },
}

/// Interactive hover state carried by the event loop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HoverState {
    pub row: Option<usize>,
    pub close: bool,
    pub diag: bool,
}

/// Pure flash gate (reduced-motion respected).
pub fn flash_active(saved_at: Option<Instant>, now: Instant, animations_on: bool) -> bool {
    match saved_at {
        Some(at) if animations_on => now.duration_since(at) < Duration::from_millis(FLASH_MS),
        _ => false,
    }
}

/// Re-export shared CJK-first font picker.
#[allow(dead_code)]
pub fn pick_fonts(dirs: &[PathBuf]) -> Vec<PathBuf> {
    glass_ui::fonts::pick_fonts(dirs)
}

/// Localized value text for one settings row.
pub fn row_value(model: &SettingsModel, row: RowKind, lang: Lang) -> String {
    use config_core::{PanelPosition, ThemePreference};
    match row {
        RowKind::Theme => t(
            lang,
            match model.edits.theme {
                ThemePreference::Light => MsgId::ValueLight,
                ThemePreference::Dark => MsgId::ValueDark,
                ThemePreference::Auto => MsgId::ValueAuto,
            },
        )
        .to_string(),
        RowKind::Blur => t(
            lang,
            if model.edits.blur {
                MsgId::ValueOn
            } else {
                MsgId::ValueOff
            },
        )
        .to_string(),
        RowKind::Opacity => format!("{}%", model.edits.opacity),
        RowKind::CornerRadius => format!("{} px", model.edits.corner_radius),
        RowKind::FontSize => format!("{} pt", model.edits.font_size),
        RowKind::PanelHeight => format!("{} px", model.edits.panel_height),
        RowKind::PanelPosition => t(
            lang,
            if model.edits.panel_position == PanelPosition::Top {
                MsgId::ValueTop
            } else {
                MsgId::ValueBottom
            },
        )
        .to_string(),
        RowKind::Hour12 => t(
            lang,
            if model.edits.hour12 {
                MsgId::ValueOn
            } else {
                MsgId::ValueOff
            },
        )
        .to_string(),
        RowKind::Animations => t(
            lang,
            if model.edits.animations {
                MsgId::ValueOn
            } else {
                MsgId::ValueOff
            },
        )
        .to_string(),
        RowKind::Audio | RowKind::Network => t(lang, MsgId::ValueOpen).to_string(),
        RowKind::Save | RowKind::Quit => String::new(),
    }
}

/// Normalized slider fill ratio (`0.0..=1.0`) for numeric rows.
fn slider_ratio(model: &SettingsModel, row: RowKind) -> Option<f32> {
    match row {
        RowKind::Opacity => Some(
            (f32::from(model.edits.opacity) - f32::from(OPACITY_UI_MIN))
                / f32::from(OPACITY_UI_MAX - OPACITY_UI_MIN),
        ),
        RowKind::CornerRadius => Some(
            (model.edits.corner_radius as f32 - RADIUS_UI_MIN as f32)
                / (RADIUS_UI_MAX - RADIUS_UI_MIN) as f32,
        ),
        RowKind::FontSize => Some(
            (f32::from(model.edits.font_size) - f32::from(FONT_SIZE_UI_MIN))
                / f32::from(FONT_SIZE_UI_MAX - FONT_SIZE_UI_MIN),
        ),
        RowKind::PanelHeight => Some(
            (model.edits.panel_height as f32 - HEIGHT_UI_MIN as f32)
                / (HEIGHT_UI_MAX - HEIGHT_UI_MIN) as f32,
        ),
        _ => None,
    }
    .map(|r| r.clamp(0.0, 1.0))
}

/// Close button rect `(x, y, size)` in logical px in the top-right titlebar.
fn close_rect(width: u32) -> (u32, u32, u32) {
    let sz = 28;
    (width.saturating_sub(14 + sz), (TITLEBAR_H - sz) / 2, sz)
}

/// Diagnostics toggle button rect `(x, y, w, h)` in logical px left of the close button.
fn diag_rect(width: u32) -> (u32, u32, u32, u32) {
    let (cx, _, _) = close_rect(width);
    let w = 72;
    let h = 26;
    (cx.saturating_sub(w + 8), (TITLEBAR_H - h) / 2, w, h)
}

/// Hit-test a surface-local logical pointer position against titlebar buttons and rows.
pub fn hit_test(width: u32, x: f64, y: f64, model: &SettingsModel) -> Option<HitTarget> {
    let (px, py) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let (cx, cy, csz) = close_rect(width);
    if px >= cx && px < cx + csz && py >= cy && py < cy + csz {
        return Some(HitTarget::CloseButton);
    }
    let (dx, dy, dw, dh) = diag_rect(width);
    if px >= dx && px < dx + dw && py >= dy && py < dy + dh {
        return Some(HitTarget::DiagButton);
    }
    if py < TITLEBAR_H {
        return Some(HitTarget::TitlebarDrag);
    }
    if model.page == Page::Settings && py >= ROWS_Y0 {
        let idx = ((py - ROWS_Y0) / ROW_H) as usize;
        if idx < model.rows.len() {
            // Right 45% of a numeric row increments; left side decrements.
            let right_half = px >= width * 55 / 100;
            return Some(HitTarget::Row {
                index: idx,
                right_half,
            });
        }
    }
    None
}

#[derive(Debug, Clone)]
pub struct PlacedLine {
    pub shaped: ShapedText,
    pub x: u32,
    pub y: u32,
    pub color: Rgba,
}

#[derive(Debug, Clone)]
pub struct RowLayout {
    pub index: usize,
    pub kind: Option<RowKind>,
    pub label: PlacedLine,
    pub value: Option<PlacedLine>,
    pub slider: Option<f32>,
    pub focused: bool,
    /// Row top coordinate in buffer pixels.
    pub y: u32,
}

#[derive(Debug, Clone)]
pub struct Frame {
    /// Logical width/height.
    pub width: u32,
    pub height: u32,
    /// Integer HiDPI buffer scale (`1..=4`).
    pub scale: u32,
    pub palette: GlassPalette,
    pub corner_radius: u32,
    pub header: PlacedLine,
    pub diag_btn: PlacedLine,
    pub rows: Vec<RowLayout>,
    pub footer: PlacedLine,
    pub flash: Option<PlacedLine>,
}

fn place(shaped: ShapedText, x: u32, y: u32, color: Rgba) -> PlacedLine {
    PlacedLine {
        shaped,
        x,
        y,
        color,
    }
}

fn centered(shaped: ShapedText, x: u32, y0: u32, band_h: u32, color: Rgba) -> PlacedLine {
    let y = y0 + band_h.saturating_sub(shaped.height_px) / 2;
    place(shaped, x, y, color)
}

/// Lay out the frosted-glass settings or diagnostics page at 1× scale.
#[allow(dead_code)]
pub fn layout_rows(
    model: &SettingsModel,
    lang: Lang,
    fonts: &FontStack,
    width: u32,
    height: u32,
) -> Frame {
    layout_rows_scaled(model, lang, fonts, width, height, 1)
}

/// Lay out the frosted-glass settings or diagnostics page at HiDPI `scale` (`1..=4`),
/// using the live `model.edits.font_size` for instant font-size preview.
pub fn layout_rows_scaled(
    model: &SettingsModel,
    lang: Lang,
    fonts: &FontStack,
    width: u32,
    height: u32,
    scale: u32,
) -> Frame {
    let s = scale.clamp(1, 4);
    let bw = width * s;
    let bh = height * s;
    let font = FontScale::from_pt(model.edits.font_size).scaled(s);
    let palette =
        GlassPalette::from_params(model.edits.theme, model.edits.opacity, model.edits.blur);
    let corner_radius = model.edits.corner_radius;
    let (dx, dy, dw, dh) = diag_rect(width);
    let diag_lbl = if model.page == Page::Diagnostics {
        if lang == Lang::ZhCn {
            "返回"
        } else {
            "Back"
        }
    } else if lang == Lang::ZhCn {
        "诊断"
    } else {
        "Diag"
    };
    let diag_shaped = shape_elided(fonts, diag_lbl, font.small_px, (dw - 8) * s);
    let diag_btn = centered(
        diag_shaped.clone(),
        dx * s + (dw * s).saturating_sub(diag_shaped.width_px) / 2,
        dy * s,
        dh * s,
        palette.text_muted,
    );

    if model.page == Page::Diagnostics {
        return layout_diag(
            model,
            lang,
            fonts,
            width,
            height,
            s,
            font,
            palette,
            corner_radius,
            diag_btn,
        );
    }

    let header = centered(
        shape_elided(fonts, t(lang, MsgId::Title), font.title_px, bw * 60 / 100),
        PAD_X * s,
        HEADER_Y * s,
        (TITLEBAR_H - HEADER_Y * 2) * s,
        palette.text,
    );

    let mut rows = Vec::new();
    for (index, &row) in model.rows.iter().enumerate() {
        let y = (ROWS_Y0 + (index as u32) * ROW_H) * s;
        let focused = index == model.focus;
        let is_save = row == RowKind::Save;
        let label_color = if is_save && focused {
            palette.text_on_accent
        } else if focused {
            palette.text
        } else if row == RowKind::Quit {
            palette.danger
        } else {
            palette.text
        };
        let label_text = t(
            lang,
            match row {
                RowKind::Theme => MsgId::RowTheme,
                RowKind::Blur => MsgId::RowBlur,
                RowKind::Opacity => MsgId::RowOpacity,
                RowKind::CornerRadius => MsgId::RowCornerRadius,
                RowKind::FontSize => MsgId::RowFontSize,
                RowKind::PanelHeight => MsgId::RowHeight,
                RowKind::PanelPosition => MsgId::RowPosition,
                RowKind::Hour12 => MsgId::RowHour12,
                RowKind::Animations => MsgId::RowAnimations,
                RowKind::Audio => MsgId::RowAudio,
                RowKind::Network => MsgId::RowNetwork,
                RowKind::Save => MsgId::RowSave,
                RowKind::Quit => MsgId::RowQuit,
            },
        );
        let max_lbl_w = if slider_ratio(model, row).is_some() {
            bw * 44 / 100
        } else {
            bw * 60 / 100
        };
        let label = centered(
            shape_elided(fonts, label_text, font.body_px, max_lbl_w),
            (PAD_X + 10) * s,
            y,
            ROW_H * s,
            label_color,
        );
        let value_text = row_value(model, row, lang);
        let value = if value_text.is_empty() {
            None
        } else {
            let shaped = fonts.shape(&value_text, font.body_px);
            let x = bw.saturating_sub((VALUE_RIGHT_PAD + 8) * s + shaped.width_px);
            let vcol = if focused {
                palette.accent
            } else {
                palette.text_muted
            };
            Some(centered(shaped, x, y, ROW_H * s, vcol))
        };
        rows.push(RowLayout {
            index,
            kind: Some(row),
            label,
            value,
            slider: slider_ratio(model, row),
            focused,
            y,
        });
    }

    let footer_y = bh.saturating_sub(FOOTER_BOTTOM_PAD * s);
    let footer = place(
        shape_elided(
            fonts,
            t(lang, MsgId::FooterHint),
            font.small_px,
            bw.saturating_sub((PAD_X * 2 + 74) * s),
        ),
        PAD_X * s,
        footer_y,
        palette.text_muted,
    );
    let flash = if model.saved_flash {
        let shaped = fonts.shape(t(lang, MsgId::SavedFlash), font.small_px);
        let x = bw.saturating_sub(VALUE_RIGHT_PAD * s + shaped.width_px);
        Some(place(shaped, x, footer_y, palette.success))
    } else {
        None
    };

    Frame {
        width,
        height,
        scale: s,
        palette,
        corner_radius,
        header,
        diag_btn,
        rows,
        footer,
        flash,
    }
}

#[allow(clippy::too_many_arguments)]
fn layout_diag(
    model: &SettingsModel,
    lang: Lang,
    fonts: &FontStack,
    width: u32,
    height: u32,
    s: u32,
    font: FontScale,
    palette: GlassPalette,
    corner_radius: u32,
    diag_btn: PlacedLine,
) -> Frame {
    let bw = width * s;
    let bh = height * s;
    let header = centered(
        fonts.shape(t(lang, MsgId::DiagTitle), font.title_px),
        PAD_X * s,
        HEADER_Y * s,
        (TITLEBAR_H - HEADER_Y * 2) * s,
        palette.text,
    );
    let mut rows = Vec::new();
    let diag_row_h = 28 * s;
    for (index, row) in model.diag.iter().enumerate() {
        let y = ROWS_Y0 * s + (index as u32) * diag_row_h;
        let (label_s, value_s): (String, String) = match row {
            DiagRow::Compositor { family } => {
                (t(lang, MsgId::DiagCompositor).to_string(), family.clone())
            }
            DiagRow::Protocol { name, tier } => (name.clone(), format!("tier={tier}")),
            DiagRow::Config { path } => (t(lang, MsgId::DiagConfig).to_string(), path.clone()),
            DiagRow::Schema { version } => (
                t(lang, MsgId::DiagSchema).to_string(),
                format!("v{version}"),
            ),
            DiagRow::Saved { unsaved } => (
                t(lang, MsgId::DiagSavedState).to_string(),
                t(
                    lang,
                    if *unsaved {
                        MsgId::DiagStateUnsaved
                    } else {
                        MsgId::DiagStateClean
                    },
                )
                .to_string(),
            ),
        };
        let label = centered(
            shape_elided(fonts, &label_s, font.small_px, bw * 55 / 100),
            (PAD_X + 6) * s,
            y,
            diag_row_h,
            palette.text,
        );
        let shaped = shape_elided(fonts, &value_s, font.small_px, bw * 38 / 100);
        let x = bw.saturating_sub(VALUE_RIGHT_PAD * s + shaped.width_px);
        let value = centered(shaped, x, y, diag_row_h, palette.text_muted);
        rows.push(RowLayout {
            index,
            kind: None,
            label,
            value: Some(value),
            slider: None,
            focused: false,
            y,
        });
    }
    let footer_y = bh.saturating_sub(FOOTER_BOTTOM_PAD * s);
    let footer = place(
        shape_elided(
            fonts,
            t(lang, MsgId::FooterHint),
            font.small_px,
            bw.saturating_sub(PAD_X * 2 * s),
        ),
        PAD_X * s,
        footer_y,
        palette.text_muted,
    );
    Frame {
        width,
        height,
        scale: s,
        palette,
        corner_radius,
        header,
        diag_btn,
        rows,
        footer,
        flash: None,
    }
}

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

    // Rows
    for row in &frame.rows {
        let row_x = (PAD_X * s) as i32;
        let row_w = bw.saturating_sub(PAD_X * 2 * s);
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

        // Visual slider track for numeric rows (Opacity / CornerRadius / FontSize / PanelHeight)
        if let Some(ratio) = row.slider {
            let track_w = 100 * s;
            let track_h = 6 * s;
            let track_x = (bw.saturating_sub((VALUE_RIGHT_PAD + 94) * s + track_w)) as i32;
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
