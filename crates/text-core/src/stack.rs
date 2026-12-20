//! FontStack: ordered fallback chain over font files + cached pure shaper.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use ab_glyph::{
    point, Font as _, FontRef, GlyphId, Outline, OutlineCurve, PxScaleFactor, ScaleFont as _,
};
use ab_glyph_rasterizer::Rasterizer;
use fontdb::{Database, Source};

use crate::{PositionedGlyph, ShapedText};

const MAX_CACHED_GLYPHS: usize = 4096;
const MAX_CACHED_ADVANCES: usize = 8192;

/// One face loaded from a font file. Owns the file bytes (`Arc`, shared
/// across the faces of a `.ttc` collection) and a `FontRef` borrowing
/// them.
struct LoadedFace {
    // Field order matters: `font` borrows `_data`, so `font` must drop
    // first (Rust drops fields in declaration order).
    font: FontRef<'static>,
    _data: Arc<Vec<u8>>,
}

#[derive(Debug, Clone)]
struct CachedGlyph {
    dx: i32,
    dy: i32,
    w: u32,
    h: u32,
    advance: f32,
    coverage: Arc<[u8]>,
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

/// An ordered fallback chain of font faces with split bounded advance-width
/// and rasterized-bitmap caches so repeated panel/popup repaints avoid
/// re-rasterizing Bezier outlines.
pub struct FontStack {
    faces: Vec<LoadedFace>,
    advances: RefCell<HashMap<(char, u32), f32>>,
    glyphs: RefCell<HashMap<(char, u32), CachedGlyph>>,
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
            let is_ttc = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ttc") || e.eq_ignore_ascii_case("otc"));
            if !is_ttc {
                if let Some(loaded) = load_face(data, 0) {
                    faces.push(loaded);
                }
                continue;
            }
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
        FontStack {
            faces,
            advances: RefCell::new(HashMap::new()),
            glyphs: RefCell::new(HashMap::new()),
        }
    }

    /// Whether no face loaded (all paths missing/invalid).
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Number of loaded faces (a `.ttc` counts once per face).
    pub fn len(&self) -> usize {
        self.faces.len()
    }

    fn insert_advance(&self, key: (char, u32), adv: f32) {
        let mut cache = self.advances.borrow_mut();
        if cache.len() >= MAX_CACHED_ADVANCES {
            cache.retain(|&(c, _), _| c.is_ascii());
            if cache.len() >= MAX_CACHED_ADVANCES / 2 {
                cache.clear();
            }
        }
        cache.insert(key, adv);
    }

    /// Horizontal advance width (in pixels) of one character at `px`, without
    /// extracting outlines or rasterizing any bitmap.
    pub fn char_advance(&self, ch: char, px: u32) -> f32 {
        let px = px.max(1);
        let key = (ch, px);
        if let Some(&adv) = self.advances.borrow().get(&key) {
            return adv;
        }
        let px_f = px as f32;
        let adv = self
            .faces
            .iter()
            .find_map(|face| {
                let id = face.font.glyph_id(ch);
                (id.0 != 0)
                    .then(|| face.font.as_scaled(em_to_ab_scale(&face.font, px_f)).h_advance(id))
            })
            .unwrap_or_else(|| (px_f * 0.8).round().max(1.0));
        self.insert_advance(key, adv);
        adv
    }

    /// Measure total horizontal pixel advance of `text` at `px` without
    /// rasterizing any glyph bitmaps.
    pub fn measure_width(&self, text: &str, px: u32) -> u32 {
        if text.is_empty() {
            return 0;
        }
        let px = px.max(1);
        let mut pen = 0.0_f32;
        for ch in text.chars() {
            pen += self.char_advance(ch, px);
        }
        pen.round().max(0.0) as u32
    }

    fn lookup_glyph(&self, ch: char, px: u32) -> CachedGlyph {
        let key = (ch, px);
        if let Some(hit) = self.glyphs.borrow().get(&key) {
            return hit.clone();
        }
        let built = self.rasterize_char(ch, px);
        {
            let mut cache = self.glyphs.borrow_mut();
            if cache.len() >= MAX_CACHED_GLYPHS {
                cache.retain(|&(c, _), _| c.is_ascii());
                if cache.len() >= MAX_CACHED_GLYPHS / 2 {
                    cache.clear();
                }
            }
            cache.insert(key, built.clone());
        }
        self.insert_advance(key, built.advance);
        built
    }

    fn rasterize_char(&self, ch: char, px: u32) -> CachedGlyph {
        let px_f = px as f32;
        let hit = self.faces.iter().find_map(|face| {
            let id = face.font.glyph_id(ch);
            (id.0 != 0).then_some((&face.font, id))
        });
        match hit {
            Some((font, id)) => {
                let ab_px = em_to_ab_scale(font, px_f);
                let advance = font.as_scaled(ab_px).h_advance(id);
                match rasterize_origin(font, id, ab_px) {
                    Some((dx, dy, w, h, coverage)) => CachedGlyph {
                        dx,
                        dy,
                        w,
                        h,
                        advance,
                        coverage: coverage.into(),
                    },
                    None => CachedGlyph {
                        dx: 0,
                        dy: 0,
                        w: 0,
                        h: 0,
                        advance,
                        coverage: Arc::from([]),
                    },
                }
            }
            None => tofu_cached(px),
        }
    }

    /// Shape `text` at an em size of `px` pixels, per character (see
    /// crate docs for the shaping limitations).
    pub fn shape(&self, text: &str, px: u32) -> ShapedText {
        if text.is_empty() {
            return ShapedText::default();
        }
        let px_clamped = px.max(1);
        let px_f = px_clamped as f32;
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

        let mut glyphs: Vec<PositionedGlyph> = Vec::with_capacity(text.len());
        let mut pen_x = 0.0_f32;
        for ch in text.chars() {
            let g = self.lookup_glyph(ch, px_clamped);
            if g.w > 0 && g.h > 0 {
                glyphs.push(PositionedGlyph {
                    x: pen_x.round() as i32 + g.dx,
                    y: ascent_px + g.dy,
                    w: g.w,
                    h: g.h,
                    coverage: g.coverage,
                });
            }
            pen_x += g.advance;
        }

        ShapedText {
            width_px: pen_x.round().max(0.0) as u32,
            height_px: (ascent_px + descent_px).max(0) as u32,
            ascent_px,
            glyphs,
        }
    }
}

/// Rasterize one glyph's outline relative to `(0, 0)` baseline origin so the
/// coverage bitmap can be cached and reused across positions.
fn rasterize_origin(
    font: &FontRef<'static>,
    id: GlyphId,
    px: f32,
) -> Option<(i32, i32, u32, u32, Vec<u8>)> {
    let outline: Outline = font.outline(id)?;
    let factor: PxScaleFactor = font.as_scaled(px).scale_factor();
    let bounds = outline.px_bounds(factor, point(0.0, 0.0));
    let w = (bounds.max.x - bounds.min.x).ceil().max(0.0) as usize;
    let h = (bounds.max.y - bounds.min.y).ceil().max(0.0) as usize;
    if w == 0 || h == 0 {
        return None;
    }

    let offset_x = -bounds.min.x;
    let offset_y = -bounds.min.y;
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

    let mut coverage = vec![0_u8; w * h];
    rasterizer.for_each_pixel_2d(|x, y, alpha| {
        let i = y as usize * w + x as usize;
        let a = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        coverage[i] = coverage[i].saturating_add(a);
    });

    Some((
        bounds.min.x.floor() as i32,
        bounds.min.y.floor() as i32,
        w as u32,
        h as u32,
        coverage,
    ))
}

/// Cached 1px hollow tofu outline for characters absent from every loaded face.
fn tofu_cached(px: u32) -> CachedGlyph {
    let w = ((px as f32) * 0.8).round().max(1.0) as u32;
    let h = px.max(1);
    let mut coverage = vec![0_u8; (w * h) as usize];
    for x in 0..w as usize {
        coverage[x] = 255;
        coverage[(h as usize - 1) * w as usize + x] = 255;
    }
    for y in 0..h as usize {
        coverage[y * w as usize] = 255;
        coverage[y * w as usize + w as usize - 1] = 255;
    }
    CachedGlyph {
        dx: 0,
        dy: -(h as i32),
        w,
        h,
        advance: w as f32,
        coverage: coverage.into(),
    }
}
