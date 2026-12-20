//! text-core — pure-Rust text stack for CJK-capable panel/launcher text
//! (M3 settings + i18n, T5.3 / ADR 0010).
//!
//! Stack: [`fontdb`] parses font files and enumerates faces (this is what
//! makes `.ttc` collections work: one file, N faces), [`ab_glyph`] supplies
//! glyph outlines/metrics and [`ab_glyph_rasterizer`] turns outline curves
//! into 8-bit alpha coverage. No fontconfig, no C bindings, no bundled
//! fonts — callers pass explicit font file paths (see [`system_font_dirs`]
//! for the conventional locations to offer).
//!
//! # Model
//!
//! A [`FontStack`] is an ordered fallback chain built from font paths.
//! [`FontStack::shape`] lays out a string **per character**: for each char
//! the first face with a non-`.notdef` glyph wins; if no face has it, a
//! visible 1px-outline "tofu box" glyph is emitted so callers can detect
//! and render the miss — shape never panics and never silently skips.
//!
//! # Limitations (documented deviations, by design for the M3 scope)
//!
//! - **Per-character shaping only.** No HarfBuzz-class complex shaping:
//!   no ligatures, no contextual forms, no reordering (Indic/Arabic
//!   joining quality is out of scope). CJK + Latin render correctly;
//!   combining marks are placed as standalone advance-width glyphs.
//! - **No kerning** and no letter-spacing: the pen advances by the
//!   glyph's horizontal advance only.
//! - **No line breaking**: `\n`/`\t` are ordinary chars — fonts rarely
//!   map them, so they show as tofu; callers wrap/split lines first.
//! - **Line metrics come from the first face** of the chain; a fallback
//!   face's own ascent/descent may differ slightly (its glyphs can
//!   overshoot the line box, as with any per-font fallback renderer).
//! - **No font bundling**: the panel's 5x7 bitmap font stays for ASCII
//!   wherever it suffices; this stack is for paths that need real fonts.
//!
//! # Example
//!
//! ```
//! use std::path::Path;
//! use text_core::FontStack;
//!
//! let stack = FontStack::from_paths(&[Path::new(
//!     "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
//! )]);
//! if !stack.is_empty() {
//!     let shaped = stack.shape("12:05", 16);
//!     assert!(shaped.width_px > 20);
//! }
//! ```

use std::sync::Arc;

mod stack;
#[cfg(test)]
mod tests;

pub use stack::FontStack;

/// One rasterized glyph, positioned relative to the composition origin
/// (top-left of the line box, y grows down).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedGlyph {
    /// Left edge of the glyph bitmap, pixels from the line-box left.
    pub x: i32,
    /// Top edge of the glyph bitmap, pixels from the line-box top.
    pub y: i32,
    /// Bitmap width in pixels.
    pub w: u32,
    /// Bitmap height in pixels.
    pub h: u32,
    /// 8-bit alpha coverage, row-major, `w * h` bytes. 0 = uncovered,
    /// 255 = fully covered (anti-aliased edges get intermediate values).
    pub coverage: Arc<[u8]>,
}

impl PositionedGlyph {
    /// Count of pixels with any coverage — the "ink" of this glyph.
    pub fn ink_pixels(&self) -> usize {
        self.coverage.iter().filter(|&&c| c > 0).count()
    }
}

/// Result of [`FontStack::shape`]: line metrics plus positioned glyphs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShapedText {
    /// Total advance width of the string, pixels (rounded).
    pub width_px: u32,
    /// Line height `ascent + descent`, pixels (rounded); 0 for empty text.
    pub height_px: u32,
    /// Baseline offset from the line-box top, pixels (ascent, rounded).
    pub ascent_px: i32,
    /// Glyphs in reading order; blank glyphs (e.g. space) emit none.
    pub glyphs: Vec<PositionedGlyph>,
}

/// Conventional system font directories, in priority order. Pure listing:
/// no existence filtering, no scanning — callers decide what to offer/load.
///
/// Covers `/usr/share/fonts`, `/usr/local/share/fonts` and the user dir
/// (`$XDG_DATA_HOME/fonts`, falling back to `~/.local/share/fonts`).
pub fn system_font_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![
        std::path::PathBuf::from("/usr/share/fonts"),
        std::path::PathBuf::from("/usr/local/share/fonts"),
    ];
    match std::env::var_os("XDG_DATA_HOME") {
        Some(x) if !x.is_empty() => dirs.push(std::path::PathBuf::from(x).join("fonts")),
        _ => {
            if let Some(home) = std::env::var_os("HOME") {
                dirs.push(std::path::PathBuf::from(home).join(".local/share/fonts"));
            }
        }
    }
    dirs
}
