//! text-ink-audit — compose shaped text into a PGM and report ink metrics.
//!
//! Usage: text-ink-audit [-o out.pgm] <font-path>... -- <text>
//!
//! Shapes `<text>` at 16px over the given fallback chain, composes the
//! glyph coverage into a grayscale canvas (white background, black text:
//! pixel = 255 - accumulated coverage) and writes it as a binary PGM
//! (P5). Prints one log-stable line:
//! `TEXT_INK width=<w> height=<h> glyphs=<n> ink=<k>`
//! where ink = composed pixels with coverage > 0.

use std::path::PathBuf;
use std::process::ExitCode;

use text_core::FontStack;

const PX: u32 = 16;

fn main() -> ExitCode {
    let mut out = PathBuf::from("out.pgm");
    let mut fonts: Vec<PathBuf> = Vec::new();
    let mut text: Vec<String> = Vec::new();

    let mut args = std::env::args().skip(1);
    let mut in_text = false;
    while let Some(arg) = args.next() {
        if in_text {
            text.push(arg);
        } else if arg == "--" {
            in_text = true;
        } else if arg == "-o" || arg == "--out" {
            match args.next() {
                Some(path) => out = PathBuf::from(path),
                None => {
                    eprintln!("error: {arg} needs a value");
                    return ExitCode::from(2);
                }
            }
        } else if arg == "-h" || arg == "--help" {
            println!("usage: text-ink-audit [-o out.pgm] <font-path>... -- <text>");
            return ExitCode::SUCCESS;
        } else {
            fonts.push(PathBuf::from(arg));
        }
    }

    if fonts.is_empty() || text.is_empty() {
        eprintln!("error: need at least one font path and text after --");
        eprintln!("usage: text-ink-audit [-o out.pgm] <font-path>... -- <text>");
        return ExitCode::from(2);
    }
    let text = text.join(" ");

    let paths: Vec<&std::path::Path> = fonts.iter().map(|p| p.as_path()).collect();
    let stack = FontStack::from_paths(&paths);
    if stack.is_empty() {
        eprintln!("error: no face loaded from {} font path(s)", paths.len());
        return ExitCode::from(3);
    }

    let shaped = stack.shape(&text, PX);
    let (w, h) = (shaped.width_px.max(1), shaped.height_px.max(1));
    // Canvas in coverage space: compose by keeping the max alpha per
    // pixel (overlapping fallback glyphs must not brighten each other).
    // Glyphs may overshoot the line box (tofu boxes, fallback faces with
    // different metrics): clip per pixel, never drop a whole glyph.
    let mut canvas = vec![0_u8; (w * h) as usize];
    for glyph in &shaped.glyphs {
        for y in 0..glyph.h {
            let cy = glyph.y as i64 + y as i64;
            if cy < 0 || cy >= h as i64 {
                continue;
            }
            for x in 0..glyph.w {
                let cx = glyph.x as i64 + x as i64;
                if cx < 0 || cx >= w as i64 {
                    continue;
                }
                let cov = glyph.coverage[(y * glyph.w + x) as usize];
                let i = (cy as u32 * w + cx as u32) as usize;
                if cov > canvas[i] {
                    canvas[i] = cov;
                }
            }
        }
    }
    let ink = canvas.iter().filter(|&&c| c > 0).count();

    if let Err(err) = std::fs::write(&out, encode_pgm(w, h, &canvas)) {
        eprintln!("error: cannot write {}: {err}", out.display());
        return ExitCode::from(4);
    }

    println!(
        "TEXT_INK width={} height={} glyphs={} ink={}",
        w,
        h,
        shaped.glyphs.len(),
        ink
    );
    ExitCode::SUCCESS
}

/// Binary PGM (P5): header + raw gray bytes, white bg / black ink
/// (pixel value = 255 - coverage).
fn encode_pgm(w: u32, h: u32, coverage: &[u8]) -> Vec<u8> {
    let mut data = format!("P5\n{w} {h}\n255\n").into_bytes();
    data.reserve(coverage.len());
    data.extend(coverage.iter().map(|&c| 255 - c));
    data
}
