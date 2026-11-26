//! Pure layout + paint over text-core (T5.4).
//!
//! `layout_rows` shapes every line once (positions, colors, the focused
//! row's accent bar) into a [`Frame`]; `paint` rasterizes that frame into
//! an XRGB8888 buffer. Both are side-effect free — the Wayland glue only
//! uploads the returned bytes. Font selection (`pick_fonts`) prefers the
//! CJK-capable Noto family so the zh_CN catalog renders real strokes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use text_core::{FontStack, ShapedText};

use crate::messages::{t, Lang, MsgId};
use crate::model::{DiagRow, Page, RowKind, SettingsModel};

/// Palette — byte-identical to `m0-panel`'s `theme::DARK` (bg #16181d,
/// accent #36689e, text #e8eaf0, dim #8c919b). Duplicated on purpose:
/// m0-settings must not depend on m0-panel (see crates/m0-panel/src/theme.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: [u8; 3],
    pub accent: [u8; 3],
    pub text: [u8; 3],
    pub dim: [u8; 3],
}

pub const DARK: Palette = Palette {
    bg: [22, 24, 29],
    accent: [54, 104, 158],
    text: [232, 234, 240],
    dim: [140, 145, 155],
};

/// Design window size, logical px (mirrored by the harness audits).
pub const WINDOW_W: u32 = 480;
pub const WINDOW_H: u32 = 420;
/// Row pitch and text size.
pub const ROW_H: u32 = 26;
pub const TEXT_PX: u32 = 15;
/// Header line top, first row top, horizontal padding.
pub const HEADER_Y: u32 = 14;
pub const ROWS_Y0: u32 = 56;
pub const PAD_X: u32 = 16;
/// Gap between the value text's right edge and the window's right edge.
pub const VALUE_RIGHT_PAD: u32 = 16;
/// Footer hint baseline offset from the bottom edge.
pub const FOOTER_BOTTOM_PAD: u32 = 30;
/// Width of the focused row's accent bar on the left edge.
pub const FOCUS_BAR_W: u32 = 3;

/// How long the "Saved" flash stays visible when animations are on
/// (T5.5 reduced-motion gating); with animations off it clears on the
/// next tick instead (no timing).
pub const FLASH_MS: u64 = 1500;

/// Pure flash gate: `Some(at)` while a save flash started at `at`.
/// Animations on → visible for [`FLASH_MS`] ms; animations off → never
/// time-gated (the save frame still draws it once, the next tick
/// clears it — "clear instantly, no timing").
pub fn flash_active(saved_at: Option<Instant>, now: Instant, animations_on: bool) -> bool {
    match saved_at {
        Some(at) if animations_on => now.duration_since(at) < Duration::from_millis(FLASH_MS),
        _ => false,
    }
}

/// Font family tiers in preference order: the CJK collection first (it
/// covers Latin + Han), then the Latin-only Noto sans, then DejaVu.
const FONT_TIERS: [&str; 3] = ["NotoSansCJK", "NotoSans", "DejaVuSans"];
/// Name fragments that deprioritize a candidate within its tier (prefer
/// the plain Regular cut of each family).
const FONT_MARKERS: [&str; 9] = [
    "Bold",
    "Italic",
    "Oblique",
    "Thin",
    "Light",
    "Medium",
    "Black",
    "DemiLight",
    "Mono",
];
const FONT_EXTS: [&str; 4] = ["ttf", "otf", "ttc", "otb"];

/// Scan `dirs` (recursively) and pick one font file per tier in
/// preference order — at most three files, regular cuts preferred,
/// deterministic by name. Pure I/O walk; no font parsing here.
pub fn pick_fonts(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in dirs {
        walk_fonts(dir, 0, &mut files);
    }
    let mut picked: Vec<PathBuf> = Vec::new();
    for tier in FONT_TIERS {
        let mut candidates: Vec<(usize, String, PathBuf)> = files
            .iter()
            .filter(|f| !picked.contains(f))
            .filter_map(|f| {
                let name = f.file_name()?.to_str()?;
                if !tier_match(name, tier) {
                    return None;
                }
                let weight = FONT_MARKERS.iter().filter(|m| name.contains(*m)).count();
                Some((weight, name.to_string(), f.clone()))
            })
            .collect();
        candidates.sort();
        if let Some((_, _, path)) = candidates.into_iter().next() {
            picked.push(path);
        }
    }
    picked
}

/// Family-boundary match: `NotoSansCJK-Regular.ttc` must satisfy the
/// `NotoSansCJK` tier but *not* the `NotoSans` tier (the char right
/// after the family name must not continue it). "DejaVuSans.ttf" has no
/// weight marker after the family, so a bare name still matches.
fn tier_match(name: &str, tier: &str) -> bool {
    let Some(pos) = name.find(tier) else {
        return false;
    };
    let after = &name[pos + tier.len()..];
    !after
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
}

fn walk_fonts(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_fonts(&path, depth + 1, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if FONT_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
                out.push(path);
            }
        }
    }
}

/// Localized value text for a row (pure).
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
        RowKind::Save | RowKind::Quit => String::new(),
    }
}

/// One shaped line placed on the canvas.
#[derive(Debug, Clone)]
pub struct PlacedLine {
    pub shaped: ShapedText,
    pub x: u32,
    pub y: u32,
    pub color: [u8; 3],
}

/// One settings row: label left, value right (Save/Quit carry none).
#[derive(Debug, Clone)]
pub struct RowLayout {
    #[allow(dead_code)] // checked by unit tests
    pub index: usize,
    pub label: PlacedLine,
    pub value: Option<PlacedLine>,
    pub focused: bool,
    /// Top edge of the row's 26px band (also the accent bar's extent).
    pub y: u32,
}

/// A fully laid-out frame (pure data; `paint` consumes it).
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub header: PlacedLine,
    pub rows: Vec<RowLayout>,
    pub footer: PlacedLine,
    /// "Saved" acknowledgement, top-right of the footer line.
    pub flash: Option<PlacedLine>,
}

fn place(shaped: ShapedText, x: u32, y: u32, color: [u8; 3]) -> PlacedLine {
    PlacedLine {
        shaped,
        x,
        y,
        color,
    }
}

/// Vertically center a shaped line inside a `band_h` tall band starting
/// at `y0`.
fn centered(shaped: ShapedText, x: u32, y0: u32, band_h: u32, color: [u8; 3]) -> PlacedLine {
    let y = y0 + band_h.saturating_sub(shaped.height_px) / 2;
    place(shaped, x, y, color)
}

/// Shape and place every line of the settings UI for a `(width, height)`
/// surface. Pure given the font stack.
pub fn layout_rows(
    model: &SettingsModel,
    lang: Lang,
    fonts: &FontStack,
    width: u32,
    height: u32,
) -> Frame {
    if model.page == Page::Diagnostics {
        return layout_diag(model, lang, fonts, width, height);
    }
    let header = centered(
        fonts.shape(t(lang, MsgId::Title), TEXT_PX + 4),
        PAD_X,
        HEADER_Y,
        ROW_H,
        DARK.text,
    );
    let mut rows = Vec::new();
    for (index, row) in model.rows.iter().enumerate() {
        let y = ROWS_Y0 + (index as u32) * ROW_H;
        let focused = index == model.focus;
        let color = if focused { DARK.text } else { DARK.dim };
        let label = centered(
            fonts.shape(
                t(
                    lang,
                    match row {
                        RowKind::Theme => MsgId::RowTheme,
                        RowKind::PanelHeight => MsgId::RowHeight,
                        RowKind::PanelPosition => MsgId::RowPosition,
                        RowKind::Hour12 => MsgId::RowHour12,
                        RowKind::Animations => MsgId::RowAnimations,
                        RowKind::Save => MsgId::RowSave,
                        RowKind::Quit => MsgId::RowQuit,
                    },
                ),
                TEXT_PX,
            ),
            PAD_X,
            y,
            ROW_H,
            color,
        );
        let value_text = row_value(model, *row, lang);
        let value = if value_text.is_empty() {
            None
        } else {
            let shaped = fonts.shape(&value_text, TEXT_PX);
            let x = width.saturating_sub(VALUE_RIGHT_PAD + shaped.width_px);
            Some(centered(shaped, x, y, ROW_H, color))
        };
        rows.push(RowLayout {
            index,
            label,
            value,
            focused,
            y,
        });
    }
    let footer_y = height.saturating_sub(FOOTER_BOTTOM_PAD);
    let footer = place(
        fonts.shape(t(lang, MsgId::FooterHint), TEXT_PX - 3),
        PAD_X,
        footer_y,
        DARK.dim,
    );
    let flash = if model.saved_flash {
        let shaped = fonts.shape(t(lang, MsgId::SavedFlash), TEXT_PX - 3);
        let x = width.saturating_sub(VALUE_RIGHT_PAD + shaped.width_px);
        Some(place(shaped, x, footer_y, DARK.accent))
    } else {
        None
    };
    Frame {
        width,
        height,
        header,
        rows,
        footer,
        flash,
    }
}

/// The read-only diagnostics page (T5.5): compositor family, protocol
/// tiers, config path/schema/state. No focus bar; values right-aligned.
fn layout_diag(
    model: &SettingsModel,
    lang: Lang,
    fonts: &FontStack,
    width: u32,
    height: u32,
) -> Frame {
    let header = centered(
        fonts.shape(t(lang, MsgId::DiagTitle), TEXT_PX + 4),
        PAD_X,
        HEADER_Y,
        ROW_H,
        DARK.text,
    );
    let mut rows = Vec::new();
    for (index, row) in model.diag.iter().enumerate() {
        let y = ROWS_Y0 + (index as u32) * ROW_H;
        let (label, value): (String, String) = match row {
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
        let shaped = fonts.shape(&label, TEXT_PX);
        let label = centered(shaped, PAD_X, y, ROW_H, DARK.text);
        let shaped = fonts.shape(&value, TEXT_PX);
        let x = width.saturating_sub(VALUE_RIGHT_PAD + shaped.width_px);
        let value = centered(shaped, x, y, ROW_H, DARK.dim);
        rows.push(RowLayout {
            index,
            label,
            value: Some(value),
            focused: false,
            y,
        });
    }
    let footer_y = height.saturating_sub(FOOTER_BOTTOM_PAD);
    let footer = place(
        fonts.shape(t(lang, MsgId::FooterHint), TEXT_PX - 3),
        PAD_X,
        footer_y,
        DARK.dim,
    );
    Frame {
        width,
        height,
        header,
        rows,
        footer,
        flash: None,
    }
}

/// Rasterize a [`Frame`] into `buf` (XRGB8888, `width*height*4` bytes).
/// Pure buffer builder: fills the background, draws the focused rows'
/// accent bars, then alpha-blends every glyph's coverage onto it.
pub fn paint(frame: &Frame, palette: &Palette, buf: &mut [u8]) {
    let w = frame.width as usize;
    let h = frame.height as usize;
    if buf.len() < w * h * 4 {
        return;
    }
    // Byte order is B,G,R,X (little-endian Xrgb8888, the same order
    // m0-panel writes): R/B swapped here survives unit tests (they read
    // the same buffer) but shows channel-swapped under a real compositor.
    for px in buf[..w * h * 4].chunks_exact_mut(4) {
        px[0] = palette.bg[2];
        px[1] = palette.bg[1];
        px[2] = palette.bg[0];
        px[3] = 0xff;
    }
    for row in &frame.rows {
        if !row.focused {
            continue;
        }
        for y in row.y..row.y + ROW_H {
            for x in 0..FOCUS_BAR_W {
                blend_px(buf, w, h, x, y, palette.accent, 255);
            }
        }
    }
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
        draw_line(buf, w, h, line);
    }
}

fn draw_line(buf: &mut [u8], w: usize, h: usize, line: &PlacedLine) {
    for glyph in &line.shaped.glyphs {
        let gx = line.x as i64 + glyph.x as i64;
        let gy = line.y as i64 + glyph.y as i64;
        for py in 0..glyph.h {
            for px in 0..glyph.w {
                let cov = glyph.coverage[(py * glyph.w + px) as usize];
                if cov == 0 {
                    continue;
                }
                let x = gx + px as i64;
                let y = gy + py as i64;
                if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
                    continue;
                }
                blend_px(buf, w, h, x as u32, y as u32, line.color, cov);
            }
        }
    }
}

/// Source-over blend of one pixel with an 8-bit alpha (XRGB8888 layout).
fn blend_px(buf: &mut [u8], w: usize, _h: usize, x: u32, y: u32, color: [u8; 3], alpha: u8) {
    // Buffer layout is B,G,R,X (see `paint`): color channels swap on the
    // way in and out so the pure-blend math stays RGB.
    let (r, g, b) = (color[0], color[1], color[2]);
    let i = (y as usize * w + x as usize) * 4;
    if alpha == 255 {
        buf[i] = b;
        buf[i + 1] = g;
        buf[i + 2] = r;
        return;
    }
    let a = alpha as u32;
    let inv = 255 - a;
    buf[i] = ((b as u32 * a + buf[i] as u32 * inv) / 255) as u8;
    buf[i + 1] = ((g as u32 * a + buf[i + 1] as u32 * inv) / 255) as u8;
    buf[i + 2] = ((r as u32 * a + buf[i + 2] as u32 * inv) / 255) as u8;
}
