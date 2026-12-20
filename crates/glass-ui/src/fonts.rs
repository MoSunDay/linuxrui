//! Shared CJK-first system font discovery and eliding text layout over `text-core`.

use std::path::{Path, PathBuf};

use config_core::{DEFAULT_FONT_SIZE_PT, FONT_SIZE_PT_RANGE};
use text_core::{FontStack, ShapedText};

/// Unified logical pixel typography scale derived from a single `font_size_pt`
/// setting at standard 96 logical DPI (`1 pt = 4/3 logical px`), matching
/// Pango/GTK/Qt/CSS/egui sizing 1:1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FontScale {
    /// Source point size (`8..=20` pt).
    pub pt: u8,
    /// Primary UI text size in logical pixels (`round(pt * 4 / 3)`).
    /// `12pt -> 16px`, matching `terminator-rust` `font_size: 16.0`.
    pub body_px: u32,
    /// Secondary captions, comments, and hints (~82% of body).
    pub small_px: u32,
    /// Window titles and notification summaries (~115% of body).
    pub title_px: u32,
}

impl FontScale {
    /// Derive pixel sizes from `pt` (clamped to `config_core::FONT_SIZE_PT_RANGE`).
    pub fn from_pt(pt: u8) -> Self {
        let (lo, hi) = FONT_SIZE_PT_RANGE;
        let clamped = pt.clamp(lo, hi);
        let body_px = (u32::from(clamped) * 4 + 1) / 3;
        let small_px = (body_px * 82 / 100).max(10);
        let title_px = (body_px * 115 / 100).max(body_px + 2);
        Self {
            pt: clamped,
            body_px,
            small_px,
            title_px,
        }
    }

    /// Scale pixel sizes by an integer Wayland HiDPI buffer scale (`1..=4`).
    pub fn scaled(self, scale: u32) -> Self {
        let s = scale.clamp(1, 4);
        Self {
            pt: self.pt,
            body_px: self.body_px * s,
            small_px: self.small_px * s,
            title_px: self.title_px * s,
        }
    }
}

impl Default for FontScale {
    fn default() -> Self {
        Self::from_pt(DEFAULT_FONT_SIZE_PT)
    }
}

/// Preferred font family tiers: Inter (SF Pro optical twin for Latin/digits)
/// followed by CJK collection (PingFang-like DemiLight/Regular Han), then fallbacks.
const FONT_TIERS: [&str; 6] = [
    "Inter",
    "NotoSansCJK",
    "NotoSans",
    "DejaVuSans",
    "Ubuntu",
    "DroidSansFallback",
];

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

/// Scan `dirs` recursively and pick one regular font file per tier in preference order.
pub fn pick_fonts(dirs: &[PathBuf]) -> Vec<PathBuf> {
    pick_fonts_for_family(dirs, "")
}

/// Like [`pick_fonts`], optionally prioritizing files matching `family` (e.g. `"Ubuntu"`)
/// before falling back through the CJK + Latin system tiers.
pub fn pick_fonts_for_family(dirs: &[PathBuf], family: &str) -> Vec<PathBuf> {
    pick_fonts_for_pair(dirs, family, "")
}

/// Scan `dirs` and prioritize both `ui_family` (Latin/UI) and `cjk_family` (Han/CJK)
/// before falling back through the default CJK + Latin system tiers.
pub fn pick_fonts_for_pair(dirs: &[PathBuf], ui_family: &str, cjk_family: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in dirs {
        walk_fonts(dir, 0, &mut files);
    }
    let mut tiers: Vec<String> = Vec::with_capacity(FONT_TIERS.len() + 2);
    push_family_tier(&mut tiers, ui_family);
    push_family_tier(&mut tiers, cjk_family);
    for tier in FONT_TIERS {
        if !tiers.iter().any(|t| t.eq_ignore_ascii_case(tier)) {
            tiers.push(tier.to_string());
        }
    }

    let cjk_prefers_regular = !cjk_family.trim().is_empty() && !cjk_family.contains("DemiLight");
    let mut picked: Vec<PathBuf> = Vec::new();
    for tier in &tiers {
        let mut candidates: Vec<(usize, String, PathBuf)> = files
            .iter()
            .filter(|f| !picked.contains(f))
            .filter_map(|f| {
                let name = f.file_name()?.to_str()?;
                if !tier_match(name, tier) {
                    return None;
                }
                let mut weight = FONT_MARKERS.iter().filter(|m| name.contains(*m)).count();
                // Prefer PingFang-like refined DemiLight weight for Noto Sans CJK when installed,
                // unless the caller explicitly asked for a non-DemiLight CJK face.
                if tier.eq_ignore_ascii_case("NotoSansCJK") {
                    if !cjk_prefers_regular && name.contains("DemiLight") && !name.contains("Mono")
                    {
                        weight = 0;
                    } else if weight == 0 {
                        weight = 1;
                    } else {
                        weight += 1;
                    }
                }
                Some((weight, name.to_string(), f.clone()))
            })
            .collect();
        candidates.sort();
        if let Some((_, _, path)) = candidates.into_iter().next() {
            picked.push(path);
            // Cap to 3 fonts (primary UI + CJK + symbol/Latin fallback) so
            // m0-panel, m0-settings, and m0-decor avoid loading redundant faces.
            if picked.len() >= 3 {
                break;
            }
        }
    }
    picked
}

fn push_family_tier(tiers: &mut Vec<String>, family: &str) {
    let normalized: String = family
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if !normalized.is_empty()
        && !normalized.eq_ignore_ascii_case("NotoSans")
        && !normalized.eq_ignore_ascii_case("NotoSansCJK")
        && !normalized.eq_ignore_ascii_case("NotoSansCJKSC")
        && !tiers.iter().any(|t| t.eq_ignore_ascii_case(&normalized))
    {
        tiers.push(normalized);
    }
}

/// Load a ready-to-use system [`FontStack`] covering CJK + Latin.
pub fn load_system_fonts() -> (FontStack, Vec<PathBuf>) {
    load_fonts_for_pair("", "")
}

/// Load a system [`FontStack`] honoring `family` when present, with CJK fallback.
pub fn load_fonts_for_family(family: &str) -> (FontStack, Vec<PathBuf>) {
    load_fonts_for_pair(family, "")
}

/// Resolve ordered system font paths honoring `(ui_family, cjk_family)` without
/// loading or discarding any `FontStack` bytes (used by `m0-xconsoler` and
/// `load_fonts_for_pair`).
pub fn resolve_font_paths_for_pair(ui_family: &str, cjk_family: &str) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for fam in [ui_family, cjk_family] {
        if !fam.trim().is_empty() {
            if let Some(p) = crate::font_catalog::resolve_font_file(fam) {
                if !paths.contains(&p) {
                    paths.push(p);
                }
            }
        }
    }
    for p in pick_fonts_for_pair(&text_core::system_font_dirs(), ui_family, cjk_family) {
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    paths
}

/// Load a system [`FontStack`] honoring exact `(ui_family, cjk_family)` via fontconfig
/// lookup first, followed by filesystem tier fallbacks so CJK + Latin glyphs never tofu.
pub fn load_fonts_for_pair(ui_family: &str, cjk_family: &str) -> (FontStack, Vec<PathBuf>) {
    let paths = resolve_font_paths_for_pair(ui_family, cjk_family);
    let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    (FontStack::from_paths(&refs), paths)
}

/// Single-pass `O(L)` elision: measures character advances without rasterizing
/// and calls `fonts.shape()` exactly once on the final visible string.
pub fn shape_elided(fonts: &FontStack, text: &str, px: u32, max_w: u32) -> ShapedText {
    if text.is_empty() || max_w == 0 {
        return ShapedText::default();
    }
    let px = px.max(1);
    let limit = max_w as f32;
    let ell_w = fonts.char_advance('…', px);
    let budget = (limit - ell_w).max(0.0);

    let mut used = 0.0_f32;
    let mut cut_byte = 0usize;
    let mut overflowed = false;
    for (byte_idx, ch) in text.char_indices() {
        let adv = fonts.char_advance(ch, px);
        if used + adv <= budget {
            cut_byte = byte_idx + ch.len_utf8();
        }
        used += adv;
        if used.round() > limit {
            overflowed = true;
            break;
        }
    }
    if !overflowed {
        return fonts.shape(text, px);
    }
    let mut out = String::with_capacity(cut_byte + 3);
    out.push_str(&text[..cut_byte]);
    out.push('…');
    fonts.shape(&out, px)
}

/// Fast line count for [`wrap_lines`] using pure `char_advance` width math
/// (zero glyph shaping or bitmap allocations; used by hover hit-testing).
pub fn wrap_line_count(
    fonts: &FontStack,
    text: &str,
    px: u32,
    max_w: u32,
    max_lines: usize,
) -> usize {
    if text.is_empty() || max_w == 0 || max_lines == 0 {
        return 0;
    }
    let px = px.max(1);
    let limit = max_w as f32;
    let mut lines = 0usize;
    let mut current = String::new();
    let mut cur_w = 0.0_f32;

    for raw_line in text.lines() {
        for ch in raw_line.chars() {
            if lines >= max_lines {
                return max_lines;
            }
            let adv = fonts.char_advance(ch, px);
            if (cur_w + adv).round() <= limit || current.is_empty() {
                current.push(ch);
                cur_w += adv;
            } else {
                if let Some(sp) = current.rfind(' ') {
                    if sp > 0 && !ch.is_whitespace() {
                        lines += 1;
                        let tail = current[sp + 1..].to_string();
                        current = tail;
                        current.push(ch);
                        cur_w = current.chars().map(|c| fonts.char_advance(c, px)).sum();
                        continue;
                    }
                }
                lines += 1;
                current.clear();
                if ch.is_whitespace() {
                    cur_w = 0.0;
                } else {
                    current.push(ch);
                    cur_w = adv;
                }
            }
        }
        if !current.is_empty() && lines < max_lines {
            lines += 1;
            current.clear();
            cur_w = 0.0;
        }
    }
    lines.min(max_lines)
}

/// Single-pass `O(L)` word-wrap (handles both space-separated Latin and
/// character-breakable CJK) into at most `max_lines` lines each fitting within
/// `max_w` pixels, measuring via `char_advance` and shaping each output line once.
pub fn wrap_lines(
    fonts: &FontStack,
    text: &str,
    px: u32,
    max_w: u32,
    max_lines: usize,
) -> Vec<ShapedText> {
    if text.is_empty() || max_w == 0 || max_lines == 0 {
        return Vec::new();
    }
    let px = px.max(1);
    let limit = max_w as f32;
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut cur_w = 0.0_f32;

    for raw_line in text.lines() {
        for ch in raw_line.chars() {
            if lines.len() >= max_lines {
                break;
            }
            let adv = fonts.char_advance(ch, px);
            if (cur_w + adv).round() <= limit || current.is_empty() {
                current.push(ch);
                cur_w += adv;
            } else {
                // Prefer breaking at last ASCII whitespace when available.
                if let Some(sp) = current.rfind(' ') {
                    if sp > 0 && !ch.is_whitespace() {
                        let head = current[..sp].trim_end().to_string();
                        let tail = current[sp + 1..].to_string();
                        lines.push(head);
                        current = tail;
                        current.push(ch);
                        cur_w = current.chars().map(|c| fonts.char_advance(c, px)).sum();
                        continue;
                    }
                }
                lines.push(current.trim_end().to_string());
                if ch.is_whitespace() {
                    current.clear();
                    cur_w = 0.0;
                } else {
                    current.clear();
                    current.push(ch);
                    cur_w = adv;
                }
            }
        }
        if !current.is_empty() && lines.len() < max_lines {
            lines.push(current.trim_end().to_string());
            current.clear();
            cur_w = 0.0;
        }
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
    }
    lines
        .into_iter()
        .enumerate()
        .map(|(i, line)| {
            if i + 1 == max_lines {
                shape_elided(fonts, &line, px, max_w)
            } else {
                fonts.shape(&line, px)
            }
        })
        .collect()
}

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
