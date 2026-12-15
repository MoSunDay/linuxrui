//! Premultiplied `Argb8888` software rasterizer for frosted-glass Wayland surfaces.
//!
//! Wayland's `wl_shm::Format::Argb8888` stores little-endian premultiplied bytes
//! `[B_premul, G_premul, R_premul, A]`. Every primitive here composites in exact
//! premultiplied Porter-Duff source-over space so rounded edges and anti-aliased
//! glyphs blend seamlessly over a blurred Wayland compositor backdrop.

use text_core::ShapedText;

use crate::icons::RgbaIcon;
use crate::palette::{GlassPalette, Rgba};

/// Borrowed premultiplied `Argb8888` pixel buffer.
pub struct Canvas<'a> {
    pub buf: &'a mut [u8],
    pub width: u32,
    pub height: u32,
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u8], width: u32, height: u32) -> Self {
        Self { buf, width, height }
    }

    /// Clear every pixel to fully transparent (`0x0000_0000`).
    pub fn clear_transparent(&mut self) {
        let len = ((self.width as usize) * (self.height as usize) * 4).min(self.buf.len());
        self.buf[..len].fill(0);
    }

    /// Overwrite one pixel directly with premultiplied `(r, g, b, a)` (straight inputs).
    #[inline]
    pub fn set_straight(&mut self, x: u32, y: u32, c: Rgba) {
        if x >= self.width || y >= self.height {
            return;
        }
        let i = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if i + 3 >= self.buf.len() {
            return;
        }
        let a = u32::from(c.a);
        self.buf[i] = ((u32::from(c.b) * a + 127) / 255) as u8;
        self.buf[i + 1] = ((u32::from(c.g) * a + 127) / 255) as u8;
        self.buf[i + 2] = ((u32::from(c.r) * a + 127) / 255) as u8;
        self.buf[i + 3] = c.a;
    }

    /// Blend one straight-RGBA color modulated by an extra 8-bit coverage mask
    /// onto the premultiplied destination pixel.
    #[inline]
    pub fn blend_px(&mut self, x: i32, y: i32, c: Rgba, coverage: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || coverage == 0 {
            return;
        }
        let sa = (u32::from(c.a) * u32::from(coverage) + 127) / 255;
        if sa == 0 {
            return;
        }
        let i = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        if i + 3 >= self.buf.len() {
            return;
        }
        if sa == 255 {
            self.buf[i] = c.b;
            self.buf[i + 1] = c.g;
            self.buf[i + 2] = c.r;
            self.buf[i + 3] = 255;
            return;
        }
        let sr = (u32::from(c.r) * sa + 127) / 255;
        let sg = (u32::from(c.g) * sa + 127) / 255;
        let sb = (u32::from(c.b) * sa + 127) / 255;
        let inv = 255 - sa;
        let db = u32::from(self.buf[i]);
        let dg = u32::from(self.buf[i + 1]);
        let dr = u32::from(self.buf[i + 2]);
        let da = u32::from(self.buf[i + 3]);

        self.buf[i] = (sb + (db * inv + 127) / 255).min(255) as u8;
        self.buf[i + 1] = (sg + (dg * inv + 127) / 255).min(255) as u8;
        self.buf[i + 2] = (sr + (dr * inv + 127) / 255).min(255) as u8;
        self.buf[i + 3] = (sa + (da * inv + 127) / 255).min(255) as u8;
    }

    /// Fill an axis-aligned rectangle with source-over blending.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: u32, h: u32, c: Rgba) {
        if w == 0 || h == 0 || c.a == 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w as i32).min(self.width as i32);
        let y1 = (y + h as i32).min(self.height as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend_px(px, py, c, 255);
            }
        }
    }

    /// Fill a smooth anti-aliased rounded rectangle using a signed distance field.
    pub fn fill_rounded_rect(&mut self, x: i32, y: i32, w: u32, h: u32, radius: f32, c: Rgba) {
        if w == 0 || h == 0 || c.a == 0 {
            return;
        }
        let r = radius.clamp(0.0, (w.min(h) as f32) * 0.5);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w as i32).min(self.width as i32);
        let y1 = (y + h as i32).min(self.height as i32);
        let cx = x as f32 + (w as f32) * 0.5;
        let cy = y as f32 + (h as f32) * 0.5;
        let bx = (w as f32) * 0.5 - r;
        let by = (h as f32) * 0.5 - r;

        for py in y0..y1 {
            let dy = (py as f32 + 0.5 - cy).abs() - by;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - bx;
                let dist = rounded_box_sdf(dx, dy, r);
                let cov = sdf_coverage(dist);
                if cov > 0 {
                    self.blend_px(px, py, c, cov);
                }
            }
        }
    }

    /// Draw a 1px anti-aliased rounded rectangle border.
    #[allow(clippy::too_many_arguments)]
    pub fn stroke_rounded_rect(
        &mut self,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        radius: f32,
        thickness: f32,
        c: Rgba,
    ) {
        if w == 0 || h == 0 || c.a == 0 || thickness <= 0.0 {
            return;
        }
        let r = radius.clamp(0.0, (w.min(h) as f32) * 0.5);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w as i32).min(self.width as i32);
        let y1 = (y + h as i32).min(self.height as i32);
        let cx = x as f32 + (w as f32) * 0.5;
        let cy = y as f32 + (h as f32) * 0.5;
        let bx = (w as f32) * 0.5 - r;
        let by = (h as f32) * 0.5 - r;

        for py in y0..y1 {
            let dy = (py as f32 + 0.5 - cy).abs() - by;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - bx;
                let dist = rounded_box_sdf(dx, dy, r);
                // Band from -thickness to 0.0
                if dist <= 0.75 && dist >= -(thickness + 0.75) {
                    let outer = (0.5 - dist).clamp(0.0, 1.0);
                    let inner = (dist + thickness + 0.5).clamp(0.0, 1.0);
                    let cov = ((outer * inner) * 255.0).round() as u8;
                    if cov > 0 {
                        self.blend_px(px, py, c, cov);
                    }
                }
            }
        }
    }

    /// Render a complete frosted-glass card/window/bar surface with vertical
    /// top sheen gradient, luminous top specular highlight, and crisp glass border.
    pub fn fill_glass_surface(
        &mut self,
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        radius: f32,
        pal: &GlassPalette,
    ) {
        if w == 0 || h == 0 {
            return;
        }
        let r = radius.clamp(0.0, (w.min(h) as f32) * 0.5);
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w as i32).min(self.width as i32);
        let y1 = (y + h as i32).min(self.height as i32);
        let cx = x as f32 + (w as f32) * 0.5;
        let cy = y as f32 + (h as f32) * 0.5;
        let bx = (w as f32) * 0.5 - r;
        let by = (h as f32) * 0.5 - r;
        let inv_h = 1.0 / (h.max(1) as f32);

        for py in y0..y1 {
            let t = ((py - y) as f32 * inv_h).clamp(0.0, 1.0);
            // Smooth top-sheen gradient fading into base surface.
            let sheen = (1.0 - t * 2.2).clamp(0.0, 1.0);
            let row_col = lerp_rgba(pal.surface, pal.surface_top, sheen * 0.65);
            let dy = (py as f32 + 0.5 - cy).abs() - by;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - bx;
                let dist = rounded_box_sdf(dx, dy, r);
                let cov = sdf_coverage(dist);
                if cov > 0 {
                    self.blend_px(px, py, row_col, cov);
                }
            }
        }
        // Subtle 1px luminous glass border + brighter top specular edge.
        self.stroke_rounded_rect(x, y, w, h, r, 1.0, pal.border);
        if r <= 0.5 {
            self.fill_rect(x, y, w, 1, pal.highlight);
        } else {
            let inset = (r * 0.7).ceil() as i32;
            let span = w.saturating_sub((inset * 2) as u32);
            if span > 0 {
                self.fill_rect(x + inset, y + 1, span, 1, pal.highlight);
            }
        }
    }

    /// Render a borderless full-bleed frosted-glass bar surface (smooth vertical
    /// tint without any white top/bottom edge lines).
    pub fn fill_glass_bar(&mut self, x: i32, y: i32, w: u32, h: u32, pal: &GlassPalette) {
        if w == 0 || h == 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w as i32).min(self.width as i32);
        let y1 = (y + h as i32).min(self.height as i32);
        let inv_h = 1.0 / (h.max(1) as f32);
        for py in y0..y1 {
            let t = ((py - y) as f32 * inv_h).clamp(0.0, 1.0);
            let sheen = (1.0 - t * 2.0).clamp(0.0, 1.0);
            let row_col = lerp_rgba(pal.surface, pal.surface_top, sheen * 0.45);
            for px in x0..x1 {
                self.blend_px(px, py, row_col, 255);
            }
        }
    }

    /// Render a [`ShapedText`] run at `(x, y)` (top-left of line box).
    pub fn draw_shaped(&mut self, x: i32, y: i32, shaped: &ShapedText, color: Rgba) {
        for glyph in &shaped.glyphs {
            let gx = x + glyph.x;
            let gy = y + glyph.y;
            for py in 0..glyph.h {
                for px in 0..glyph.w {
                    let cov = glyph.coverage[(py * glyph.w + px) as usize];
                    if cov > 0 {
                        self.blend_px(gx + px as i32, gy + py as i32, color, cov);
                    }
                }
            }
        }
    }

    /// Blit a straight-RGBA [`RgbaIcon`] centered/placed at `(x, y)`.
    pub fn blit_icon(&mut self, x: i32, y: i32, icon: &RgbaIcon) {
        for py in 0..icon.height {
            for px in 0..icon.width {
                let idx = ((py * icon.width + px) * 4) as usize;
                let a = icon.rgba[idx + 3];
                if a == 0 {
                    continue;
                }
                let c = Rgba::new(icon.rgba[idx], icon.rgba[idx + 1], icon.rgba[idx + 2], a);
                self.blend_px(x + px as i32, y + py as i32, c, 255);
            }
        }
    }

    /// Draw a clean 3x3 frosted app-launcher grid icon inside `(x, y, size, size)`.
    pub fn draw_apps_icon(&mut self, x: i32, y: i32, size: u32, color: Rgba) {
        let cell = (size / 4).max(2);
        let gap = ((size.saturating_sub(cell * 3)) / 2).max(2);
        let total = cell * 3 + gap * 2;
        let ox = x + (size.saturating_sub(total) / 2) as i32;
        let oy = y + (size.saturating_sub(total) / 2) as i32;
        for gy in 0..3 {
            for gx in 0..3 {
                let px = ox + (gx * (cell + gap)) as i32;
                let py = oy + (gy * (cell + gap)) as i32;
                self.fill_rounded_rect(px, py, cell, cell, 1.0, color);
            }
        }
    }

    /// Draw a crisp power symbol (open ring + top stem) centered in `(x, y, size, size)`.
    pub fn draw_power_icon(&mut self, x: i32, y: i32, size: u32, color: Rgba) {
        let cx = x as f32 + (size as f32) * 0.5;
        let cy = y as f32 + (size as f32) * 0.53;
        let radius = (size as f32) * 0.34;
        let thick = 1.6_f32;
        for py in y..y + size as i32 {
            for px in x..x + size as i32 {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                let ring = (dist - radius).abs();
                // Leave gap at top for the vertical power stem.
                let in_top_gap = dy < 0.0 && dx.abs() < radius * 0.45;
                if !in_top_gap && ring < thick {
                    let cov = (((thick - ring) / 1.0).clamp(0.0, 1.0) * 255.0) as u8;
                    self.blend_px(px, py, color, cov);
                }
            }
        }
        // Vertical stem at top center.
        let stem_w = 2u32;
        let stem_h = ((size as f32) * 0.40).round() as u32;
        let sx = (cx - 1.0).round() as i32;
        let sy = y + ((size as f32) * 0.12).round() as i32;
        self.fill_rounded_rect(sx, sy, stem_w, stem_h, 1.0, color);
    }

    /// Draw a crisp close (`×`) button icon inside `(x, y, size, size)`.
    pub fn draw_close_icon(&mut self, x: i32, y: i32, size: u32, color: Rgba) {
        let pad = (size as f32 * 0.28).max(3.0);
        let x0 = x as f32 + pad;
        let y0 = y as f32 + pad;
        let x1 = x as f32 + size as f32 - pad;
        let y1 = y as f32 + size as f32 - pad;
        self.draw_line(x0, y0, x1, y1, 1.5, color);
        self.draw_line(x1, y0, x0, y1, 1.5, color);
    }

    /// Draw a Wi-Fi / network icon inside `(x, y, size, size)`.
    pub fn draw_network_icon(&mut self, x: i32, y: i32, size: u32, online: bool, color: Rgba) {
        let cx = x as f32 + size as f32 * 0.5;
        let cy = y as f32 + size as f32 * 0.78;
        let dot_r = 1.6_f32;
        for py in y..y + size as i32 {
            for px in x..x + size as i32 {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= dot_r + 0.5 {
                    let cov = ((dot_r + 0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                    self.blend_px(px, py, color, cov);
                    continue;
                }
                // Upper 90-degree wedge for arcs.
                if dy < 0.0 && dx.abs() <= -dy * 1.15 {
                    for &r in &[size as f32 * 0.28, size as f32 * 0.48] {
                        let d = (dist - r).abs();
                        if d < 1.3 {
                            let cov = ((1.3 - d).clamp(0.0, 1.0) * 255.0) as u8;
                            self.blend_px(px, py, color, cov);
                        }
                    }
                }
            }
        }
        if !online {
            let x0 = x as f32 + 3.0;
            let y0 = y as f32 + 3.0;
            let x1 = x as f32 + size as f32 - 3.0;
            let y1 = y as f32 + size as f32 - 3.0;
            self.draw_line(x0, y0, x1, y1, 1.6, Rgba::rgb(248, 113, 113));
        }
    }

    /// Draw a speaker/volume icon inside `(x, y, size, size)`.
    pub fn draw_volume_icon(&mut self, x: i32, y: i32, size: u32, muted: bool, color: Rgba) {
        let s = size as i32;
        // Speaker body
        self.fill_rect(
            x + s / 6,
            y + s * 3 / 8,
            (s / 5).max(2) as u32,
            (s / 4).max(4) as u32,
            color,
        );
        // Speaker cone
        let cone_x0 = x + s / 3;
        let cone_x1 = x + s * 3 / 5;
        let mid_y = y + s / 2;
        for px in cone_x0..=cone_x1 {
            let t = (px - cone_x0) as f32 / (cone_x1 - cone_x0).max(1) as f32;
            let half = (s as f32 * 0.14 + t * (s as f32 * 0.22)).round() as i32;
            self.fill_rect(px, mid_y - half, 1, (half * 2 + 1).max(1) as u32, color);
        }
        if muted {
            self.draw_line(
                (x + s * 2 / 3) as f32,
                (y + s / 3) as f32,
                (x + s - 2) as f32,
                (y + s * 2 / 3) as f32,
                1.5,
                Rgba::rgb(248, 113, 113),
            );
            self.draw_line(
                (x + s - 2) as f32,
                (y + s / 3) as f32,
                (x + s * 2 / 3) as f32,
                (y + s * 2 / 3) as f32,
                1.5,
                Rgba::rgb(248, 113, 113),
            );
        } else {
            let cx = (x + s * 3 / 5) as f32;
            let cy = mid_y as f32;
            for py in y..y + s {
                for px in (x + s * 3 / 5)..x + s {
                    let dx = px as f32 + 0.5 - cx;
                    let dy = py as f32 + 0.5 - cy;
                    if dx > 0.0 && dy.abs() <= dx * 1.1 {
                        let dist = (dx * dx + dy * dy).sqrt();
                        let d = (dist - s as f32 * 0.24).abs();
                        if d < 1.2 {
                            let cov = ((1.2 - d).clamp(0.0, 1.0) * 255.0) as u8;
                            self.blend_px(px, py, color, cov);
                        }
                    }
                }
            }
        }
    }

    /// Draw a notification bell icon inside `(x, y, size, size)`, with an
    /// optional diagonal slash when Do-Not-Disturb is active.
    pub fn draw_bell_icon(&mut self, x: i32, y: i32, size: u32, dnd: bool, color: Rgba) {
        let s = size as f32;
        let cx = x as f32 + s * 0.5;
        let top_y = y as f32 + s * 0.16;
        let body_h = s * 0.54;
        let body_w = (s * 0.54).max(4.0);
        self.fill_rounded_rect(
            (cx - body_w * 0.5).round() as i32,
            top_y.round() as i32,
            body_w.round() as u32,
            body_h.round() as u32,
            body_w * 0.45,
            color,
        );
        let lip_w = (s * 0.72).max(6.0);
        let lip_h = (s * 0.12).max(2.0);
        let lip_y = top_y + body_h - lip_h * 0.5;
        self.fill_rounded_rect(
            (cx - lip_w * 0.5).round() as i32,
            lip_y.round() as i32,
            lip_w.round() as u32,
            lip_h.round() as u32,
            lip_h * 0.5,
            color,
        );
        let clapper_w = (s * 0.22).max(2.0);
        self.fill_rounded_rect(
            (cx - clapper_w * 0.5).round() as i32,
            (lip_y + lip_h + 1.0).round() as i32,
            clapper_w.round() as u32,
            (s * 0.14).max(2.0).round() as u32,
            clapper_w * 0.5,
            color,
        );
        if dnd {
            self.draw_line(
                x as f32 + s * 0.16,
                y as f32 + s * 0.16,
                x as f32 + s * 0.84,
                y as f32 + s * 0.84,
                (s * 0.10).max(1.6),
                Rgba::rgb(248, 113, 113),
            );
        }
    }

    /// Draw a sun/brightness icon inside `(x, y, size, size)`.
    pub fn draw_sun_icon(&mut self, x: i32, y: i32, size: u32, color: Rgba) {
        let s = size as f32;
        let cx = x as f32 + s * 0.5;
        let cy = y as f32 + s * 0.5;
        let r = (s * 0.22).max(2.0);
        self.fill_rounded_rect(
            (cx - r).round() as i32,
            (cy - r).round() as i32,
            (r * 2.0).round() as u32,
            (r * 2.0).round() as u32,
            r,
            color,
        );
        let inner = s * 0.32;
        let outer = s * 0.45;
        let thick = (s * 0.08).max(1.3);
        for k in 0..8 {
            let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
            let (sa, ca) = ang.sin_cos();
            self.draw_line(
                cx + ca * inner,
                cy + sa * inner,
                cx + ca * outer,
                cy + sa * outer,
                thick,
                color,
            );
        }
    }

    /// Draw a horizontal battery icon inside `(x, y, width, height)` with a
    /// proportional charge level fill bar and an optional charging lightning bolt.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_battery_icon(
        &mut self,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        percent: u8,
        charging: bool,
        outline: Rgba,
        fill: Rgba,
        bolt: Rgba,
    ) {
        if width < 10 || height < 8 {
            return;
        }
        let w = width as f32;
        let h = height as f32;
        let body_h = (h * 0.68).round().max(9.0) as u32;
        let cap_w = (w * 0.10).round().max(2.0) as u32;
        let cap_gap = (w * 0.045).round().max(1.0) as u32;
        let body_w = width.saturating_sub(cap_w + cap_gap).max(8);
        let body_x = x;
        let body_y = y + ((height.saturating_sub(body_h)) / 2) as i32;
        let stroke = (h * 0.09).clamp(1.2, 2.8);
        let radius = (body_h as f32 * 0.24).clamp(2.0, 6.0);

        // Rounded battery shell + right positive terminal cap.
        self.stroke_rounded_rect(body_x, body_y, body_w, body_h, radius, stroke, outline);
        let cap_h = (body_h as f32 * 0.44).round().max(4.0) as u32;
        let cap_x = body_x + body_w as i32 + cap_gap as i32;
        let cap_y = body_y + ((body_h.saturating_sub(cap_h)) / 2) as i32;
        self.fill_rounded_rect(
            cap_x,
            cap_y,
            cap_w,
            cap_h,
            (cap_w as f32 * 0.45).max(1.0),
            outline,
        );

        // Proportional inner charge level fill bar.
        let pad = (stroke + (h * 0.045).max(0.8)).round() as u32;
        let inner_w = body_w.saturating_sub(pad * 2);
        let inner_h = body_h.saturating_sub(pad * 2);
        if inner_w > 0 && inner_h > 0 && percent > 0 {
            let fill_w = ((inner_w as u64 * u64::from(percent.min(100)) + 50) / 100)
                .max(2)
                .min(inner_w as u64) as u32;
            let inner_r = (inner_h as f32 * 0.22).max(1.0);
            self.fill_rounded_rect(
                body_x + pad as i32,
                body_y + pad as i32,
                fill_w,
                inner_h,
                inner_r,
                fill,
            );
        }

        // High-contrast charging lightning bolt centered across the battery body.
        if charging {
            let cx = body_x as f32 + body_w as f32 * 0.5;
            let cy = body_y as f32 + body_h as f32 * 0.5;
            let dx = body_w as f32 * 0.13;
            let dy = body_h as f32 * 0.42;
            let lw = (h * 0.085).clamp(1.2, 2.5);
            let halo_w = lw + (h * 0.08).clamp(1.2, 2.2);
            let halo = Rgba::new(14, 18, 28, 170);
            let segs = [
                (cx + dx * 0.45, cy - dy, cx - dx, cy + dy * 0.06),
                (cx - dx, cy + dy * 0.06, cx + dx, cy - dy * 0.06),
                (cx + dx, cy - dy * 0.06, cx - dx * 0.45, cy + dy),
            ];
            for (x0, y0, x1, y1) in segs {
                self.draw_line(x0, y0, x1, y1, halo_w, halo);
            }
            for (x0, y0, x1, y1) in segs {
                self.draw_line(x0, y0, x1, y1, lw, bolt);
            }
        }
    }

    /// Draw an anti-aliased line segment between `(x0, y0)` and `(x1, y1)`.
    pub fn draw_line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: Rgba) {
        let min_x = (x0.min(x1) - width - 1.0).floor() as i32;
        let max_x = (x0.max(x1) + width + 1.0).ceil() as i32;
        let min_y = (y0.min(y1) - width - 1.0).floor() as i32;
        let max_y = (y0.max(y1) + width + 1.0).ceil() as i32;
        let vx = x1 - x0;
        let vy = y1 - y0;
        let len2 = (vx * vx + vy * vy).max(1e-6);
        let half = width * 0.5;
        for py in min_y.max(0)..max_y.min(self.height as i32) {
            for px in min_x.max(0)..max_x.min(self.width as i32) {
                let wx = px as f32 + 0.5 - x0;
                let wy = py as f32 + 0.5 - y0;
                let t = ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0);
                let dx = wx - vx * t;
                let dy = wy - vy * t;
                let dist = (dx * dx + dy * dy).sqrt() - half;
                let cov = sdf_coverage(dist);
                if cov > 0 {
                    self.blend_px(px, py, color, cov);
                }
            }
        }
    }
}

#[inline]
fn rounded_box_sdf(dx: f32, dy: f32, r: f32) -> f32 {
    let qx = dx.max(0.0);
    let qy = dy.max(0.0);
    (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - r
}

#[inline]
fn sdf_coverage(dist: f32) -> u8 {
    ((0.5 - dist).clamp(0.0, 1.0) * 255.0).round() as u8
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

#[inline]
fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    Rgba::new(
        lerp_u8(a.r, b.r, t),
        lerp_u8(a.g, b.g, t),
        lerp_u8(a.b, b.b, t),
        lerp_u8(a.a, b.a, t),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use config_core::ThemePreference;

    #[test]
    fn premultiplied_glass_surface_leaves_rounded_corners_transparent() {
        let mut buf = vec![0u8; 64 * 64 * 4];
        let pal = GlassPalette::from_params(ThemePreference::Dark, 78, true);
        let mut c = Canvas::new(&mut buf, 64, 64);
        c.clear_transparent();
        c.fill_glass_surface(0, 0, 64, 64, 14.0, &pal);
        // Corner pixel (0, 0) outside rounded rect stays fully transparent.
        assert_eq!(buf[3], 0);
        // Center pixel has non-zero translucent alpha matching ~78%.
        let mid = (32 * 64 + 32) * 4;
        assert!(buf[mid + 3] > 170 && buf[mid + 3] < 230);
        // Premultiplied invariant: RGB channels never exceed A.
        assert!(buf[mid] <= buf[mid + 3]);
        assert!(buf[mid + 1] <= buf[mid + 3]);
        assert!(buf[mid + 2] <= buf[mid + 3]);
    }

    #[test]
    fn battery_icon_reflects_charge_level_and_charging_bolt() {
        let mut low = vec![0u8; 48 * 32 * 4];
        let mut high = vec![0u8; 48 * 32 * 4];
        let mut chg = vec![0u8; 48 * 32 * 4];
        let outline = Rgba::rgb(240, 244, 250);
        let fill = Rgba::rgb(74, 222, 128);
        let bolt = Rgba::rgb(255, 255, 255);
        Canvas::new(&mut low, 48, 32)
            .draw_battery_icon(2, 2, 42, 28, 20, false, outline, fill, bolt);
        Canvas::new(&mut high, 48, 32)
            .draw_battery_icon(2, 2, 42, 28, 90, false, outline, fill, bolt);
        Canvas::new(&mut chg, 48, 32)
            .draw_battery_icon(2, 2, 42, 28, 50, true, outline, fill, bolt);

        let non_zero_alpha = |b: &[u8]| b.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count();
        assert!(non_zero_alpha(&high) > non_zero_alpha(&low));
        assert_ne!(low, chg);
        assert_ne!(high, chg);
    }
}
