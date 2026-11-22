//! Unit tests for the text-core stack. Font-dependent tests use host
//! fonts (NotoSansCJK ttc + DejaVuSans ttf) and skip with a note when a
//! path is missing, so the suite stays runnable on any host.

use std::path::Path;

use crate::{system_font_dirs, FontStack, ShapedText};

const CJK_TTC: &str = "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc";
const LATIN_TTF: &str = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf";

fn cjk_path() -> Option<&'static Path> {
    let p = Path::new(CJK_TTC);
    p.exists().then_some(p)
}

fn latin_path() -> Option<&'static Path> {
    let p = Path::new(LATIN_TTF);
    p.exists().then_some(p)
}

/// Total pixels with coverage > 0 across all glyphs of a composition.
fn ink(shaped: &ShapedText) -> usize {
    shaped.glyphs.iter().map(|g| g.ink_pixels()).sum()
}

fn shape_paths(paths: &[&Path], text: &str, px: u32) -> ShapedText {
    FontStack::from_paths(paths).shape(text, px)
}

#[test]
fn latin_digits_16px_have_width_and_ink() {
    let Some(path) = latin_path().or_else(cjk_path) else {
        eprintln!("SKIP: no host font at {LATIN_TTF} or {CJK_TTC}");
        return;
    };
    let shaped = shape_paths(&[path], "12:05", 16);
    assert!(shaped.width_px > 20, "width {} not > 20", shaped.width_px);
    assert!(ink(&shaped) > 50, "ink {} not > 50", ink(&shaped));
    assert_eq!(shaped.glyphs.len(), 5, "one glyph per digit/colon");
    // Bitmap-font-size sanity: a narrow glyph must advance less than a
    // wide one at the same px.
    let i = shape_paths(&[path], "i", 16);
    let w = shape_paths(&[path], "W", 16);
    assert!(
        i.width_px < w.width_px,
        "i={} not < W={}",
        i.width_px,
        w.width_px
    );
}

#[test]
fn cjk_settings_renders_dense_glyphs() {
    let Some(path) = cjk_path() else {
        eprintln!("SKIP: no host NotoSansCJK at {CJK_TTC}");
        return;
    };
    let shaped = shape_paths(&[path], "设置", 16);
    assert_eq!(shaped.glyphs.len(), 2, "one glyph per CJK char");
    for (i, g) in shaped.glyphs.iter().enumerate() {
        assert!(
            g.ink_pixels() >= 30,
            "char #{i}: ink {} < 30 (w={} h={})",
            g.ink_pixels(),
            g.w,
            g.h
        );
    }
    assert!(
        shaped.width_px > 20,
        "two CJK glyphs at 16px are ~32px wide"
    );
}

#[test]
fn fallback_chain_fills_cjk_from_secondary() {
    let (Some(latin), Some(cjk)) = (latin_path(), cjk_path()) else {
        eprintln!("SKIP: fallback test needs {LATIN_TTF} and {CJK_TTC}");
        return;
    };
    // Control: latin-only stack misses '设' → tofu box (w=round(16*0.8)=13,
    // h=16, hollow 1px outline → exactly the perimeter as ink).
    let tofu = shape_paths(&[latin], "设", 16);
    assert_eq!(tofu.glyphs.len(), 1);
    let t = &tofu.glyphs[0];
    let perimeter = (2 * (t.w + t.h) - 4) as usize;
    assert_eq!((t.w, t.h), (13, 16), "tofu box geometry");
    assert_eq!(t.ink_pixels(), perimeter, "tofu box is a hollow outline");

    // Real chain: latin primary, CJK secondary → '设' renders from the
    // fallback with more ink than the hollow tofu perimeter and a
    // different bitmap geometry. Measured on this host: fallback glyph
    // w=11 h≈15 ink=74 vs tofu w=13 h=16 ink=54.
    let chained = shape_paths(&[latin, cjk], "设", 16);
    assert_eq!(chained.glyphs.len(), 1);
    let g = &chained.glyphs[0];
    assert!(
        g.ink_pixels() > perimeter,
        "fallback ink {} not > tofu perimeter {}",
        g.ink_pixels(),
        perimeter
    );
    assert_ne!((g.w, g.h), (13, 16), "fallback glyph is not the tofu box");
}

#[test]
fn missing_char_yields_visible_tofu_box() {
    // U+10437 DESERET CAPITAL LETTER HWIH: absent from both DejaVu Sans
    // and Noto Sans CJK (verified on this host; if a future host font
    // adds it, the control assertion below fails loudly).
    let path = latin_path().or_else(cjk_path);
    let Some(path) = path else {
        eprintln!("SKIP: no host font for tofu test");
        return;
    };
    let shaped = shape_paths(&[path], "\u{10437}", 16);
    assert_eq!(shaped.glyphs.len(), 1, "missing char is never skipped");
    let g = &shaped.glyphs[0];
    assert!(g.w > 0 && g.h > 0, "tofu box must be visible");
    assert!(g.ink_pixels() > 0, "tofu box must have ink");
    assert_eq!(
        g.coverage.len(),
        (g.w * g.h) as usize,
        "row-major w*h buffer"
    );
}

#[test]
fn empty_and_whitespace_text_never_panic() {
    let paths: Vec<&Path> = cjk_path().into_iter().collect();
    let empty = shape_paths(&paths, "", 16);
    assert_eq!(
        (empty.width_px, empty.height_px, empty.ascent_px),
        (0, 0, 0)
    );
    assert!(empty.glyphs.is_empty());

    let ws = shape_paths(&paths, "   ", 16);
    assert!(ws.glyphs.is_empty(), "blanks emit no glyph bitmaps");
    assert!(ws.width_px > 0, "blanks still advance the pen");

    // Degenerate stacks and sizes must not panic either.
    let no_fonts = FontStack::from_paths(&[]).shape("设置", 16);
    assert_eq!(no_fonts.glyphs.len(), 2, "tofu without any font loaded");
    assert!(no_fonts.width_px > 0);
    let zero_px = shape_paths(&paths, "12", 0);
    assert!(zero_px.width_px > 0, "px=0 is clamped to 1, still shaped");
}

#[test]
fn system_font_dirs_lists_conventional_paths() {
    let dirs = system_font_dirs();
    assert!(dirs.contains(&"/usr/share/fonts".into()));
    assert!(dirs.contains(&"/usr/local/share/fonts".into()));
    assert!(
        dirs.iter().any(|d| d.ends_with("fonts")),
        "a user font dir is always listed: {dirs:?}"
    );
}

#[test]
fn ttc_collection_contributes_multiple_faces() {
    let Some(path) = cjk_path() else {
        eprintln!("SKIP: no host NotoSansCJK at {CJK_TTC}");
        return;
    };
    let stack = FontStack::from_paths(&[path]);
    assert!(!stack.is_empty());
    assert!(stack.len() > 1, "ttc collection has multiple faces");
}
