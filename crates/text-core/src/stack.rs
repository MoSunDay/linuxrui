//! FontStack: ordered fallback chain over font files + the pure shaper.

use std::path::Path;
use std::sync::Arc;

use ab_glyph::{
    point, Font as _, FontRef, GlyphId, Outline, OutlineCurve, PxScaleFactor, ScaleFont as _,
};
use ab_glyph_rasterizer::Rasterizer;
use fontdb::{Database, Source};

use crate::{PositionedGlyph, ShapedText};

/// One face loaded from a font file. Owns the file bytes (`Arc`, shared
/// across the faces of a `.ttc` collection) and a `FontRef` borrowing
/// them.
struct LoadedFace {
    // Field order matters: `font` borrows `_data`, so `font` must drop
    // first (Rust drops fields in declaration order).
    font: FontRef<'static>,
    _data: Arc<Vec<u8>>,
}

/// Load one face of a font file as an `ab_glyph` handle.
///
/// `data` must stay alive for as long as the returned face; the returned
/// struct keeps its own `Arc` clone, which is what makes the `'static`
/// borrow sound.
fn load_face(data: Arc<Vec<u8>>, index: u32) -> Option<LoadedFace> {
    let bytes = data.as_slice();
    // SAFETY: the byte buffer is kept alive by the `Arc` stored in the
    // same struct (declared after `font`, so it drops last), and neither
    // the struct nor anything else frees or shrinks it meanwhile. The
    // lifetime is therefore effectively bounded by the struct, which is
    // exactly what `FontRef<'static>` claims.
    let static_bytes: &'static [u8] =
        unsafe { std::slice::from_raw_parts(bytes.as_ptr(), bytes.len()) };
    let font = FontRef::try_from_slice_and_index(static_bytes, index).ok()?;
    Some(LoadedFace { font, _data: data })
}

/// An ordered fallback chain of font faces (see crate docs).
///
/// Pure data: loading reads the given files once; [`FontStack::shape`]
/// borrows `&self` and returns owned results. No globals, no caching.
pub struct FontStack {
    faces: Vec<LoadedFace>,
}

/// Convert CSS/Pango/FreeType EM pixel size (`pt * 96 / 72`) into `ab_glyph`'s
/// `PxScale` (which scales `height_unscaled = ascent - descent` rather than `units_per_em`).
fn em_to_ab_scale(font: &FontRef<'static>, em_px: f32) -> f32 {
    match font.units_per_em() {
        Some(upm) if upm > 0.0 => em_px * (font.height_unscaled() / upm),
        _ => em_px,
    }
}

impl FontStack {
    /// Build a stack from explicit font file paths, in fallback order.
    ///
    /// Each readable file is parsed with fontdb purely to enumerate its
    /// faces (a `.ttc` collection contributes every face, in file order);
    /// unreadable or unparseable files are skipped, never fatal. Faces
    /// keep a single shared copy of their file's bytes.
    pub fn from_paths(paths: &[&Path]) -> Self {
        let mut faces = Vec::new();
        for path in paths {
            let data: Arc<Vec<u8>> = match std::fs::read(path) {
                Ok(bytes) => Arc::new(bytes),
                Err(_) => continue,
            };
            let mut db = Database::new();
            // Shared-Arc binary source: fontdb parses face info (and thus
            // validates the face + exposes its collection index) without
            // copying the bytes.
            db.load_font_source(Source::Binary(data.clone()));
            // Prefer Simplified Chinese (SC) faces inside CJK `.ttc` collections
            // so Han glyphs render with authentic SC forms instead of JP/KR defaults.
            let mut face_order: Vec<(u8, u32)> = db
                .faces()
                .map(|face| {
                    let is_sc = face.families.iter().any(|(fam, _)| {
                        fam.ends_with(" SC") || fam.contains(" SC ") || fam.contains("CJK SC")
                    });
                    (u8::from(!is_sc), face.index)
                })
                .collect();
            face_order.sort_by_key(|&(prio, idx)| (prio, idx));
            for (_, idx) in face_order {
                if let Some(loaded) = load_face(data.clone(), idx) {
                    faces.push(loaded);
                }
            }
        }
        FontStack { faces }
    }

    /// Whether no face loaded (all paths missing/invalid).
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Number of loaded faces (a `.ttc` counts once per face).
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    /// Shape `text` at an em size of `px` pixels, per character (see
    /// crate docs for the shaping limitations).
    ///
    /// Baseline sits at `ascent_px` from the line-box top; the pen starts
    /// at x=0 and advances by each glyph's horizontal advance (no
    /// kerning, no letter-spacing). Chars missing from every face get a
    /// tofu box instead of being skipped. Empty text → all-zero dims.
    pub fn shape(&self, text: &str, px: u32) -> ShapedText {
        if text.is_empty() {
            return ShapedText::default();
        }
        let px_f = px.max(1) as f32;
        // Line metrics from the primary face; sane defaults when empty so
        // tofu-only shaping still works without any font.
        let (ascent_px, descent_px) = match self.faces.first() {
            Some(face) => {
                let scaled = face.font.as_scaled(em_to_ab_scale(&face.font, px_f));
                (
                    scaled.ascent().round() as i32,
                    (-scaled.descent()).round() as i32,
                )
            }
            None => ((px_f * 0.8).round() as i32, (px_f * 0.2).round() as i32),
        };
        let baseline = ascent_px as f32;

        let mut glyphs: Vec<PositionedGlyph> = Vec::new();
        let mut pen_x = 0.0_f32;
        for ch in text.chars() {
            // First face with a non-.notdef glyph for this char wins.
            let hit = self.faces.iter().find_map(|face| {
                let id = face.font.glyph_id(ch);
                (id.0 != 0).then_some((&face.font, id))
            });
            match hit {
                Some((font, id)) => {
                    let ab_px = em_to_ab_scale(font, px_f);
                    if let Some(glyph) = rasterize(font, id, ab_px, pen_x, baseline) {
                        glyphs.push(glyph);
                    }
                    pen_x += font.as_scaled(ab_px).h_advance(id);
                }
                None => {
                    let (glyph, advance) = tofu_glyph(px.max(1), pen_x, baseline);
                    glyphs.push(glyph);
                    pen_x += advance;
                }
            }
        }

        ShapedText {
            width_px: pen_x.round().max(0.0) as u32,
            height_px: (ascent_px + descent_px).max(0) as u32,
            ascent_px,
            glyphs,
        }
    }
}

/// Rasterize one glyph's outline at `px` em size with its pen origin at
/// (`pen_x`, `baseline`), into a coverage bitmap (see crate docs).
///
/// Pure transform + fold over the outline curves; returns `None` for
/// glyphs without an outline or with an empty pixel bounds (e.g. space).
fn rasterize(
    font: &FontRef<'static>,
    id: GlyphId,
    px: f32,
    pen_x: f32,
    baseline: f32,
) -> Option<PositionedGlyph> {
    let outline: Outline = font.outline(id)?;
    let factor: PxScaleFactor = font.as_scaled(px).scale_factor();
    let bounds = outline.px_bounds(factor, point(pen_x, baseline));
    let w = (bounds.max.x - bounds.min.x).ceil().max(0.0) as usize;
    let h = (bounds.max.y - bounds.min.y).ceil().max(0.0) as usize;
    if w == 0 || h == 0 {
        return None;
    }

    // Map unscaled font units into bitmap pixels: x scales up and flips
    // y (font y-up → raster y-down), then the pen origin minus the bounds
    // minimum recentres everything into the bitmap.
    let offset_x = pen_x - bounds.min.x;
    let offset_y = baseline - bounds.min.y;
    let map = |x: f32, y: f32| {
        point(
            x * factor.horizontal + offset_x,
            -y * factor.vertical + offset_y,
        )
    };

    let mut rasterizer = Rasterizer::new(w, h);
    for curve in &outline.curves {
        match *curve {
            OutlineCurve::Line(p0, p1) => rasterizer.draw_line(map(p0.x, p0.y), map(p1.x, p1.y)),
            OutlineCurve::Quad(p0, p1, p2) => {
                rasterizer.draw_quad(map(p0.x, p0.y), map(p1.x, p1.y), map(p2.x, p2.y))
            }
            OutlineCurve::Cubic(p0, p1, p2, p3) => rasterizer.draw_cubic(
                map(p0.x, p0.y),
                map(p1.x, p1.y),
                map(p2.x, p2.y),
                map(p3.x, p3.y),
            ),
        }
    }

    // Accumulate signed-area coverage (0..≥1 per pixel) into saturated
    // u8 alpha; winding is already resolved by the rasterizer.
    let mut coverage = vec![0_u8; w * h];
    rasterizer.for_each_pixel_2d(|x, y, alpha| {
        let i = y as usize * w + x as usize;
        let a = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        coverage[i] = coverage[i].saturating_add(a);
    });

    Some(PositionedGlyph {
        x: bounds.min.x.floor() as i32,
        y: bounds.min.y.floor() as i32,
        w: w as u32,
        h: h as u32,
        coverage,
    })
}

/// The tofu box for a char no face provides: a 1px-outline rectangle,
/// `w = 0.8 * px`, `h = px`, sitting on the baseline. Returns the glyph
/// and the pen advance to use for it.
fn tofu_glyph(px: u32, pen_x: f32, baseline: f32) -> (PositionedGlyph, f32) {
    let w = ((px as f32) * 0.8).round().max(1.0) as u32;
    let h = px.max(1);
    let mut coverage = vec![0_u8; (w * h) as usize];
    // 1px hollow outline: top & bottom rows, left & right columns.
    for x in 0..w as usize {
        coverage[x] = 255;
        coverage[(h as usize - 1) * w as usize + x] = 255;
    }
    for y in 0..h as usize {
        coverage[y * w as usize] = 255;
        coverage[y * w as usize + w as usize - 1] = 255;
    }
    let x = pen_x.round() as i32;
    let glyph = PositionedGlyph {
        x,
        y: (baseline - h as f32).round() as i32,
        w,
        h,
        coverage,
    };
    (glyph, w as f32)
}
