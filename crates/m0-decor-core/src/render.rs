//! Pure frosted-glass titlebar pixel renderer (`Argb8888` premultiplied BGRA).

use glass_ui::canvas::Canvas;
use glass_ui::fonts::shape_elided;
use glass_ui::icons::{IconCache, RgbaIcon};
use glass_ui::palette::Rgba;
use text_core::FontStack;

use crate::layout::{compute_layout, HIT_CLOSE, HIT_MAXIMIZE, HIT_MINIMIZE};

/// Visual theme parameters passed into pure titlebar painting.
#[derive(Debug, Clone, Copy)]
pub struct DecorTheme {
    pub dark: bool,
    pub opacity: u8,
    pub blur: bool,
    pub font_px: u32,
}

fn bg_color(theme: DecorTheme, active: bool) -> Rgba {
    let pct = theme.opacity.clamp(30, 100);
    let a_pct = pct as f32 / 100.0;
    let alpha = if !theme.blur || pct >= 100 {
        255
    } else if theme.dark {
        let frac = if active { a_pct * 0.85 } else { a_pct * 0.72 };
        (frac.clamp(0.24, 0.96) * 255.0).round() as u8
    } else {
        let frac = if active { a_pct * 0.90 } else { a_pct * 0.78 };
        (frac.clamp(0.27, 0.98) * 255.0).round() as u8
    };
    if theme.dark {
        if active {
            Rgba::new(20, 25, 38, alpha)
        } else {
            Rgba::new(17, 21, 32, alpha)
        }
    } else if active {
        Rgba::new(238, 243, 252, alpha)
    } else {
        Rgba::new(230, 237, 248, alpha)
    }
}

fn title_ink(theme: DecorTheme, active: bool) -> Rgba {
    if theme.dark {
        if active {
            Rgba::new(242, 245, 250, 248)
        } else {
            Rgba::new(165, 178, 199, 215)
        }
    } else if active {
        Rgba::new(20, 26, 38, 245)
    } else {
        Rgba::new(76, 88, 112, 210)
    }
}

fn resolve_icon(icons: &mut IconCache, app_id: &str, px: u32) -> Option<RgbaIcon> {
    let lower = app_id.trim().to_ascii_lowercase();
    let stripped = lower.strip_suffix(".desktop").unwrap_or(&lower);
    let tail = stripped.rsplit('.').next().unwrap_or(stripped);
    let alias = match stripped {
        "terminator-rust" | "alacritty" | "kitty" | "wezterm" | "xconsoler" | "xcbar" | "xterm" => {
            Some("utilities-terminal")
        }
        "foot" => Some("foot"),
        "pcmanfm" | "org.gnome.nautilus" | "nemo" | "thunar" => Some("system-file-manager"),
        "google-chrome" | "google-chrome-stable" | "com.google.chrome" => Some("google-chrome"),
        "firefox_firefox" | "firefox-esr" | "org.mozilla.firefox" => Some("firefox"),
        "dev.zed.zed" | "zed" => Some("zed"),
        "wechat" | "wechatappex" => Some("wechat"),
        "copyq" => Some("copyq"),
        "wdisplays" => Some("preferences-desktop-display"),
        _ => None,
    };
    for name in [app_id.trim(), stripped, tail]
        .into_iter()
        .chain(alias)
        .chain((stripped == "foot").then_some("utilities-terminal"))
    {
        if !name.is_empty() {
            if let Some(ic) = icons.get(name, px) {
                return Some(ic.clone());
            }
        }
    }
    None
}

/// Pure titlebar renderer returning premultiplied BGRA (`Argb8888` little-endian) pixels
/// of dimensions `(width * scale) x ((title_h + border) * scale)`.
#[allow(clippy::too_many_arguments)]
pub fn render_titlebar(
    fonts: &FontStack,
    icons: &mut IconCache,
    title: &str,
    app_id: &str,
    width: u32,
    title_h: u32,
    border: u32,
    scale: u32,
    active: bool,
    hover_hit: u32,
    theme: DecorTheme,
) -> Vec<u8> {
    let s = scale.clamp(1, 4);
    let logical_h = title_h + border;
    let bw = width.max(1) * s;
    let bh = logical_h.max(1) * s;
    let mut buf = vec![0u8; (bw * bh * 4) as usize];
    let mut c = Canvas::new(&mut buf, bw, bh);
    c.clear_transparent();

    let bg = bg_color(theme, active);
    c.fill_rect(0, 0, bw, bh, bg);

    // Subtle 1px top specular glass rim + bottom separator hairline.
    let rim = if theme.dark {
        Rgba::new(255, 255, 255, if active { 34 } else { 18 })
    } else {
        Rgba::new(255, 255, 255, if active { 145 } else { 95 })
    };
    c.fill_rect(0, 0, bw, s, rim);
    let sep = if theme.dark {
        Rgba::new(255, 255, 255, 18)
    } else {
        Rgba::new(15, 25, 45, 26)
    };
    c.fill_rect(0, bh.saturating_sub(s) as i32, bw, s, sep);

    let layout = compute_layout(width, title_h, border);

    // Left-padded app icon.
    if let Some(ic) = resolve_icon(icons, app_id, layout.icon.w * s) {
        let ix = (layout.icon.x * s) as i32;
        let iy = (layout.icon.y * s) as i32;
        c.blit_icon(ix, iy, &ic);
    }

    // Horizontally AND vertically centered window title (never overlaps icon/buttons).
    let max_tw = layout.title_x1.saturating_sub(layout.title_x0) * s;
    if max_tw >= 16 * s && !title.trim().is_empty() {
        let font_px = theme.font_px.clamp(10, 22) * s;
        let shaped = shape_elided(fonts, title.trim(), font_px, max_tw);
        let ideal_x = bw.saturating_sub(shaped.width_px) / 2;
        let min_x = layout.title_x0 * s;
        let max_x = (layout.title_x1 * s).saturating_sub(shaped.width_px);
        let tx = ideal_x.clamp(min_x, max_x.max(min_x)) as i32;
        let ty = (border * s + (title_h * s).saturating_sub(shaped.height_px) / 2) as i32;
        c.draw_shaped(tx, ty, &shaped, title_ink(theme, active));
    }

    // Right-aligned macOS-style frosted buttons (minimize / maximize / close).
    let btns = [
        (
            layout.btn_min,
            HIT_MINIMIZE,
            Rgba::new(245, 191, 79, 235),
            Rgba::new(255, 214, 115, 255),
        ),
        (
            layout.btn_max,
            HIT_MAXIMIZE,
            Rgba::new(97, 197, 84, 235),
            Rgba::new(130, 226, 116, 255),
        ),
        (
            layout.btn_close,
            HIT_CLOSE,
            Rgba::new(237, 106, 94, 235),
            Rgba::new(255, 138, 128, 255),
        ),
    ];
    for (rect, hit_id, norm, hov) in btns {
        let is_hov = hover_hit == hit_id;
        let col = if is_hov {
            hov
        } else if active {
            norm
        } else if theme.dark {
            Rgba::new(255, 255, 255, 48)
        } else {
            Rgba::new(15, 25, 45, 42)
        };
        let rx = (rect.x * s) as i32;
        let ry = (rect.y * s) as i32;
        let rw = rect.w * s;
        let rh = rect.h * s;
        c.fill_rounded_rect(rx, ry, rw, rh, (rw as f32) * 0.5, col);
        if is_hov {
            draw_button_glyph(&mut c, hit_id, rx, ry, rw, rh, s);
        }
    }

    buf
}

fn draw_button_glyph(c: &mut Canvas<'_>, hit_id: u32, rx: i32, ry: i32, rw: u32, rh: u32, s: u32) {
    let glyph = Rgba::new(30, 34, 44, 220);
    let cx = rx + (rw / 2) as i32;
    let cy = ry + (rh / 2) as i32;
    let arm = (rw / 4).max(2) as i32;
    let t = s.max(1) as i32;
    match hit_id {
        HIT_MINIMIZE => {
            c.fill_rect(cx - arm, cy - t / 2, (arm * 2) as u32, t as u32, glyph);
        }
        HIT_MAXIMIZE => {
            c.fill_rect(cx - arm, cy - t / 2, (arm * 2) as u32, t as u32, glyph);
            c.fill_rect(cx - t / 2, cy - arm, t as u32, (arm * 2) as u32, glyph);
        }
        HIT_CLOSE => {
            for d in -arm..=arm {
                c.fill_rect(cx + d - t / 2, cy + d - t / 2, t as u32, t as u32, glyph);
                c.fill_rect(cx + d - t / 2, cy - d - t / 2, t as u32, t as u32, glyph);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glass_ui::fonts::load_fonts_for_family;

    #[test]
    fn render_titlebar_produces_translucent_argb_buffer() {
        let (fonts, _) = load_fonts_for_family("Inter");
        let mut icons = IconCache::new("Papirus-Dark");
        let theme = DecorTheme {
            dark: true,
            opacity: 78,
            blur: true,
            font_px: 13,
        };
        let buf = render_titlebar(
            &fonts,
            &mut icons,
            "System Monitor · 系统监视器",
            "foot",
            600,
            28,
            2,
            2,
            true,
            HIT_CLOSE,
            theme,
        );
        assert_eq!(buf.len(), (600 * 2 * 30 * 2 * 4) as usize);
        assert!(buf[3] > 60 && buf[3] < 200);
    }
}
