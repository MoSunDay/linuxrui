//! Pure SNI icon & pixmap decoding helpers (`IconPixmap`, `IconThemePath`, file paths).

use std::path::{Path, PathBuf};

use glass_ui::icons::{decode_icon, resize_icon, RgbaIcon};

/// True when an SNI icon carries no visible image (empty `icon_name` and either
/// missing `icon_pixmap` or all pixels transparent). Used to detect app-driven
/// blank blink frames (e.g. WeChat alternating between its icon and a blank icon).
pub(crate) fn is_icon_blank(icon_name: &str, icon_pixmap: Option<&RgbaIcon>) -> bool {
    if !icon_name.trim().is_empty() {
        return false;
    }
    match icon_pixmap {
        None => true,
        Some(px) => px.rgba.as_chunks::<4>().0.iter().all(|p| p[3] < 8),
    }
}

/// Decode an SNI `a(iiay)` pixmap (big-endian ARGB32) picking the smallest
/// entry >= 32px (or the largest available) and converting to straight RGBA8888.
pub(crate) fn decode_sni_pixmap(raw: Vec<(i32, i32, Vec<u8>)>) -> Option<RgbaIcon> {
    let best = raw
        .into_iter()
        .filter(|(w, h, bytes)| {
            *w > 0
                && *h > 0
                && *w <= 512
                && *h <= 512
                && bytes.len() == (*w as usize) * (*h as usize) * 4
        })
        .min_by_key(|(w, h, _)| {
            if *w >= 32 && *h >= 32 {
                (0u8, *w)
            } else {
                (1u8, -*w)
            }
        })?;
    let (w, h, argb) = (best.0 as u32, best.1 as u32, best.2);
    let mut rgba = Vec::with_capacity(argb.len());
    for px in argb.as_chunks::<4>().0 {
        // SNI IconPixmap wire order is network byte order (big-endian): [A, R, G, B].
        rgba.push(px[1]);
        rgba.push(px[2]);
        rgba.push(px[3]);
        rgba.push(px[0]);
    }
    let raw_icon = RgbaIcon {
        width: w,
        height: h,
        rgba,
    };
    // Keep <= 64px icons (e.g. WeChat 64x64) untouched for sharp HiDPI + fast blinks;
    // pre-scale oversized bitmaps (e.g. CopyQ 256x256) once off the UI thread.
    Some(if w > 64 || h > 64 {
        resize_icon(&raw_icon, 64)
    } else {
        raw_icon
    })
}

fn find_icon_in_theme_path(theme_path: &str, icon_name: &str) -> Option<PathBuf> {
    let base = Path::new(theme_path.trim());
    let name = icon_name.trim();
    if name.is_empty() || !base.is_dir() {
        return None;
    }
    let stem = name
        .strip_suffix(".png")
        .or_else(|| name.strip_suffix(".svg"))
        .unwrap_or(name);
    let candidates = [
        base.join(name),
        base.join(format!("{stem}.png")),
        base.join(format!("{stem}.svg")),
        base.join("hicolor/48x48/apps").join(format!("{stem}.png")),
        base.join("hicolor/32x32/apps").join(format!("{stem}.png")),
        base.join("hicolor/24x24/apps").join(format!("{stem}.png")),
        base.join("hicolor/22x22/apps").join(format!("{stem}.png")),
        base.join("hicolor/scalable/apps")
            .join(format!("{stem}.svg")),
        base.join("hicolor/48x48/status")
            .join(format!("{stem}.png")),
        base.join("hicolor/32x32/status")
            .join(format!("{stem}.png")),
        base.join("hicolor/24x24/status")
            .join(format!("{stem}.png")),
        base.join("hicolor/22x22/status")
            .join(format!("{stem}.png")),
        base.join("hicolor/scalable/status")
            .join(format!("{stem}.svg")),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

/// Decode absolute-path icons (e.g. Qt `/tmp/qt-trayicon-*.png`) or `IconThemePath`
/// assets immediately on the refresh worker so `IconCache` never serves stale bytes.
pub(crate) fn resolve_icon_pair(
    icon_name: String,
    theme_path: &str,
    pixmap_raw: Option<Vec<(i32, i32, Vec<u8>)>>,
) -> (String, Option<RgbaIcon>) {
    let trimmed = icon_name.trim();
    if !trimmed.is_empty() {
        let direct = Path::new(trimmed);
        if direct.is_absolute() {
            if let Some(decoded) = decode_icon(direct, 48) {
                return (String::new(), Some(decoded));
            }
        } else if let Some(path) = find_icon_in_theme_path(theme_path, trimmed) {
            if let Some(decoded) = decode_icon(&path, 48) {
                return (String::new(), Some(decoded));
            }
        }
    }
    (icon_name, pixmap_raw.and_then(decode_sni_pixmap))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_sni_pixmap_prefers_hidpi_32_plus_and_converts_argb_to_rgba() {
        let small = [0xffu8, 0x10, 0x20, 0x30].repeat(22 * 22);
        let big = [0x80u8, 0x11, 0x22, 0x33].repeat(64 * 64);
        let icon = decode_sni_pixmap(vec![(22, 22, small), (64, 64, big)]).unwrap();
        assert_eq!((icon.width, icon.height), (64, 64));
        assert_eq!(&icon.rgba[..4], &[0x11, 0x22, 0x33, 0x80]);
    }

    #[test]
    fn decode_sni_pixmap_returns_none_for_empty_blink_off_vec() {
        assert!(decode_sni_pixmap(Vec::new()).is_none());
    }

    #[test]
    fn blank_icon_detection_handles_empty_transparent_and_visible_icons() {
        assert!(is_icon_blank("", None));
        let transparent = RgbaIcon {
            width: 4,
            height: 4,
            rgba: [0, 0, 0, 0].repeat(16),
        };
        assert!(is_icon_blank("", Some(&transparent)));
        let visible = RgbaIcon {
            width: 4,
            height: 4,
            rgba: [7, 193, 96, 255].repeat(16),
        };
        assert!(!is_icon_blank("", Some(&visible)));
        assert!(!is_icon_blank("ior", None));
    }
}
