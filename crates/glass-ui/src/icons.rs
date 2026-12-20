//! Bounded freedesktop PNG & SVG icon lookup + decode cache (pure Rust).

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Max icon file size we will read (1 MiB safety bound).
const MAX_ICON_BYTES: u64 = 1024 * 1024;
/// Max cached disk-theme icons in memory per process.
const MAX_CACHE_ENTRIES: usize = 256;
/// Max cached resized SNI tray icons (kept separate from disk-theme icons so
/// animated tray icons never evict theme icons).
const MAX_SNI_CACHE_ENTRIES: usize = 64;
const INV_255: f32 = 1.0 / 255.0;

/// Decoded straight-RGBA8888 icon at a target square pixel size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Bilinear downscale/upscale an [`RgbaIcon`] to fit inside `target_px × target_px`.
pub fn resize_icon(src: &RgbaIcon, target_px: u32) -> RgbaIcon {
    let target = target_px.clamp(8, 128);
    if src.width == 0 || src.height == 0 || (src.width == target && src.height == target) {
        return src.clone();
    }
    let mut out = vec![0u8; (target * target * 4) as usize];
    let sx = src.width as f32 / target as f32;
    let sy = src.height as f32 / target as f32;
    for dy in 0..target {
        let fy = ((dy as f32 + 0.5) * sy - 0.5).clamp(0.0, (src.height - 1) as f32);
        let y0 = fy.floor() as u32;
        let y1 = (y0 + 1).min(src.height - 1);
        let wy = fy - y0 as f32;
        for dx in 0..target {
            let fx = ((dx as f32 + 0.5) * sx - 0.5).clamp(0.0, (src.width - 1) as f32);
            let x0 = fx.floor() as u32;
            let x1 = (x0 + 1).min(src.width - 1);
            let wx = fx - x0 as f32;
            let sample = |x: u32, y: u32| -> [f32; 4] {
                let i = ((y * src.width + x) * 4) as usize;
                if i + 3 >= src.rgba.len() {
                    return [0.0; 4];
                }
                let a = src.rgba[i + 3] as f32 * INV_255;
                [
                    src.rgba[i] as f32 * a,
                    src.rgba[i + 1] as f32 * a,
                    src.rgba[i + 2] as f32 * a,
                    a,
                ]
            };
            let c00 = sample(x0, y0);
            let c10 = sample(x1, y0);
            let c01 = sample(x0, y1);
            let c11 = sample(x1, y1);
            let w00 = (1.0 - wx) * (1.0 - wy);
            let w10 = wx * (1.0 - wy);
            let w01 = (1.0 - wx) * wy;
            let w11 = wx * wy;
            let a = (c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11).clamp(0.0, 1.0);
            let di = ((dy * target + dx) * 4) as usize;
            if a > 1e-4 {
                let inv_a = 1.0 / a;
                out[di] = ((c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11) * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out[di + 1] = ((c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11) * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out[di + 2] = ((c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11) * inv_a)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                out[di + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    RgbaIcon {
        width: target,
        height: target,
        rgba: out,
    }
}

/// Bounded icon theme resolver and decoded-bitmap cache.
pub struct IconCache {
    small_dirs: Vec<PathBuf>,
    large_dirs: Vec<PathBuf>,
    cache: HashMap<(String, u32), Option<Arc<RgbaIcon>>>,
    sni_cache: HashMap<(String, u32), (u64, Arc<RgbaIcon>)>,
}

impl IconCache {
    pub fn new(preferred_theme: &str) -> Self {
        let mut themes = Vec::new();
        if !preferred_theme.is_empty() && preferred_theme != "hicolor" {
            themes.push(preferred_theme.to_string());
            if preferred_theme.starts_with("Papirus-") && !themes.iter().any(|t| t == "Papirus") {
                themes.push("Papirus".to_string());
            }
        }
        for fallback in ["Papirus-Dark", "Papirus", "Adwaita", "hicolor"] {
            if !themes.iter().any(|t| t == fallback) {
                themes.push(fallback.to_string());
            }
        }
        let mut roots = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            let h = PathBuf::from(&home);
            roots.push(h.join(".local/share/icons"));
            roots.push(h.join(".icons"));
            roots.push(h.join(".local/zed.app/share/icons"));
        }
        roots.push(PathBuf::from("/usr/local/share/icons"));
        roots.push(PathBuf::from("/usr/share/icons"));

        let small_sizes: &[&str] = &[
            "24x24", "22x22", "32x32", "48x48", "scalable", "16x16", "64x64", "24", "32", "48",
        ];
        let large_sizes: &[&str] = &[
            "48x48", "32x32", "scalable", "64x64", "128x128", "24x24", "48", "32", "64",
        ];
        let small_dirs = collect_existing_icon_dirs(&themes, &roots, small_sizes);
        let large_dirs = collect_existing_icon_dirs(&themes, &roots, large_sizes);
        Self {
            small_dirs,
            large_dirs,
            cache: HashMap::new(),
            sni_cache: HashMap::new(),
        }
    }

    /// Resolve and decode `icon_name` (or absolute path) into a `size × size` [`RgbaIcon`].
    pub fn get(&mut self, icon_name: &str, size: u32) -> Option<&RgbaIcon> {
        let key_name = icon_name.trim();
        if key_name.is_empty() || size == 0 || size > 128 {
            return None;
        }
        let key = (key_name.to_string(), size);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= MAX_CACHE_ENTRIES {
                self.cache.clear();
            }
            let decoded = self
                .find_icon_path(key_name, size)
                .and_then(|p| decode_icon(&p, size))
                .map(Arc::new);
            self.cache.insert(key.clone(), decoded);
        }
        self.cache.get(&key).and_then(|o| o.as_deref())
    }

    /// Resolve and decode `icon_name` returning a cheap shared `Arc<RgbaIcon>`
    /// (zero pixel-buffer clone on cache hit).
    pub fn get_arc(&mut self, icon_name: &str, size: u32) -> Option<Arc<RgbaIcon>> {
        let key_name = icon_name.trim();
        if key_name.is_empty() || size == 0 || size > 128 {
            return None;
        }
        let key = (key_name.to_string(), size);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= MAX_CACHE_ENTRIES {
                self.cache.clear();
            }
            let decoded = self
                .find_icon_path(key_name, size)
                .and_then(|p| decode_icon(&p, size))
                .map(Arc::new);
            self.cache.insert(key.clone(), decoded);
        }
        self.cache.get(&key).and_then(|o| o.as_ref().map(Arc::clone))
    }

    /// Resize `raw` to `size × size` once and cache the scaled bitmap in a
    /// dedicated SNI slot keyed by `(cache_key, size)` so animated tray icons
    /// overwrite in place and never evict disk-theme icons.
    pub fn resize_cached(&mut self, cache_key: &str, raw: &RgbaIcon, size: u32) -> Arc<RgbaIcon> {
        let target = size.clamp(8, 128);
        let fp = icon_fingerprint(raw);
        let key = (cache_key.to_string(), target);
        if let Some((saved_fp, hit)) = self.sni_cache.get(&key) {
            if *saved_fp == fp {
                return Arc::clone(hit);
            }
        }
        if self.sni_cache.len() >= MAX_SNI_CACHE_ENTRIES && !self.sni_cache.contains_key(&key) {
            self.sni_cache.clear();
        }
        let scaled = if raw.width == target && raw.height == target {
            Arc::new(raw.clone())
        } else {
            Arc::new(resize_icon(raw, target))
        };
        self.sni_cache.insert(key, (fp, Arc::clone(&scaled)));
        scaled
    }

    fn find_icon_path(&self, name: &str, size: u32) -> Option<PathBuf> {
        let direct = Path::new(name);
        if direct.is_absolute() && direct.is_file() {
            return Some(direct.to_path_buf());
        }
        let stem = name
            .strip_suffix(".png")
            .or_else(|| name.strip_suffix(".svg"))
            .unwrap_or(name);

        let search_dirs = if size <= 24 {
            &self.small_dirs
        } else {
            &self.large_dirs
        };
        let png_name = format!("{stem}.png");
        let svg_name = format!("{stem}.svg");
        for dir in search_dirs {
            let png = dir.join(&png_name);
            if png.is_file() {
                return Some(png);
            }
            let svg = dir.join(&svg_name);
            if svg.is_file() {
                return Some(svg);
            }
        }
        None
    }
}

fn collect_existing_icon_dirs(
    themes: &[String],
    roots: &[PathBuf],
    size_dirs: &[&str],
) -> Vec<PathBuf> {
    let categories = [
        "apps",
        "status",
        "actions",
        "categories",
        "devices",
        "places",
        "panel",
        "mimetypes",
    ];
    let mut out = Vec::new();
    for theme in themes {
        for root in roots {
            let theme_dir = root.join(theme);
            if !theme_dir.is_dir() {
                continue;
            }
            for sdir in size_dirs {
                let s_base = theme_dir.join(sdir);
                if s_base.is_dir() {
                    for cat in categories {
                        let cand = s_base.join(cat);
                        if cand.is_dir() {
                            out.push(cand);
                        }
                    }
                }
                for cat in categories {
                    let cand = theme_dir.join(cat).join(sdir);
                    if cand.is_dir() {
                        out.push(cand);
                    }
                }
            }
        }
    }
    let pixmaps = PathBuf::from("/usr/share/pixmaps");
    if pixmaps.is_dir() {
        out.push(pixmaps);
    }
    out
}

/// Decode a PNG or SVG icon file into a `target × target` straight-RGBA8888 bitmap.
pub fn decode_icon(path: &Path, target: u32) -> Option<RgbaIcon> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > MAX_ICON_BYTES {
        return None;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)?;
    match ext.as_str() {
        "png" => decode_png(path, target),
        "svg" => decode_svg(path, target),
        _ => None,
    }
}

fn decode_png(path: &Path, target: u32) -> Option<RgbaIcon> {
    let file = fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if info.width == 0 || info.height == 0 || info.width > 1024 || info.height > 1024 {
        return None;
    }
    let buf_size = reader.output_buffer_size()?;
    let mut raw = vec![0u8; buf_size];
    let frame = reader.next_frame(&mut raw).ok()?;
    let bytes = &raw[..frame.buffer_size()];
    let (sw, sh) = (frame.width, frame.height);
    let rgba = match frame.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((sw * sh * 4) as usize);
            for c in bytes.as_chunks::<3>().0 {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((sw * sh * 4) as usize);
            for c in bytes.as_chunks::<2>().0 {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((sw * sh * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };
    Some(resize_rgba(&rgba, sw, sh, target, target))
}

fn decode_svg(path: &Path, target: u32) -> Option<RgbaIcon> {
    let data = fs::read(path).ok()?;
    let opt = usvg::Options::default();
    let tree = usvg::Tree::from_data(&data, &opt).ok()?;
    let sz = tree.size();
    if sz.width() <= 0.0 || sz.height() <= 0.0 {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(target, target)?;
    let scale = (target as f32 / sz.width()).min(target as f32 / sz.height());
    let tx = (target as f32 - sz.width() * scale) * 0.5;
    let ty = (target as f32 - sz.height() * scale) * 0.5;
    let transform = tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    // Convert tiny-skia premultiplied RGBA to straight RGBA.
    let mut rgba = Vec::with_capacity((target * target * 4) as usize);
    for px in pixmap.data().as_chunks::<4>().0 {
        let a = px[3];
        if a == 0 {
            rgba.extend_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            rgba.extend_from_slice(px);
        } else {
            let af = u32::from(a);
            let r = ((u32::from(px[0]) * 255 + af / 2) / af).min(255) as u8;
            let g = ((u32::from(px[1]) * 255 + af / 2) / af).min(255) as u8;
            let b = ((u32::from(px[2]) * 255 + af / 2) / af).min(255) as u8;
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    Some(RgbaIcon {
        width: target,
        height: target,
        rgba,
    })
}

/// Simple bilinear RGBA resize preserving alpha cleanly.
fn resize_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> RgbaIcon {
    if sw == dw && sh == dh {
        return RgbaIcon {
            width: dw,
            height: dh,
            rgba: src.to_vec(),
        };
    }
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    let rx = sw as f32 / dw as f32;
    let ry = sh as f32 / dh as f32;
    for y in 0..dh {
        let fy = (y as f32 + 0.5) * ry - 0.5;
        let y0 = (fy.floor() as i32).clamp(0, sh as i32 - 1) as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let ty = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..dw {
            let fx = (x as f32 + 0.5) * rx - 0.5;
            let x0 = (fx.floor() as i32).clamp(0, sw as i32 - 1) as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let tx = (fx - x0 as f32).clamp(0.0, 1.0);
            let idx = |ix: u32, iy: u32| ((iy * sw + ix) * 4) as usize;
            let (i00, i10, i01, i11) = (idx(x0, y0), idx(x1, y0), idx(x0, y1), idx(x1, y1));
            let w00 = (1.0 - tx) * (1.0 - ty);
            let w10 = tx * (1.0 - ty);
            let w01 = (1.0 - tx) * ty;
            let w11 = tx * ty;
            let out = ((y * dw + x) * 4) as usize;
            for ch in 0..4 {
                let v = src[i00 + ch] as f32 * w00
                    + src[i10 + ch] as f32 * w10
                    + src[i01 + ch] as f32 * w01
                    + src[i11 + ch] as f32 * w11;
                dst[out + ch] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    RgbaIcon {
        width: dw,
        height: dh,
        rgba: dst,
    }
}

/// Fast 64-bit content fingerprint for SNI tray icon resize cache invalidation.
fn icon_fingerprint(raw: &RgbaIcon) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x100000001b3);
    };
    mix(&mut h, u64::from(raw.width));
    mix(&mut h, u64::from(raw.height));
    mix(&mut h, raw.rgba.len() as u64);
    if !raw.rgba.is_empty() {
        let len = raw.rgba.len();
        let step = (len / 16).max(1);
        let mut i = 0;
        while i < len {
            mix(&mut h, u64::from(raw.rgba[i]));
            i += step;
        }
        mix(&mut h, u64::from(raw.rgba[len - 1]));
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_shipped_m0_svg_icon() {
        let svg = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../deploy/packaging/icons/m0-settings.svg");
        if !svg.is_file() {
            return;
        }
        let icon = decode_icon(&svg, 24).expect("svg decodes");
        assert_eq!(icon.width, 24);
        assert_eq!(icon.height, 24);
        assert_eq!(icon.rgba.len(), 24 * 24 * 4);
        assert!(icon.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
    }
}
