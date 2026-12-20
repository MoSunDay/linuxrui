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
    /// onto the premultiplied destination pixel (zero hardware divisions).
    #[inline(always)]
    pub fn blend_px(&mut self, x: i32, y: i32, c: Rgba, coverage: u8) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 || coverage == 0 {
            return;
        }
        let sa = if coverage == 255 {
            u32::from(c.a)
        } else {
            div255(u32::from(c.a) * u32::from(coverage))
        };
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
        let sr = div255(u32::from(c.r) * sa);
        let sg = div255(u32::from(c.g) * sa);
        let sb = div255(u32::from(c.b) * sa);
        let da = u32::from(self.buf[i + 3]);
        if da == 0 {
            self.buf[i] = sb as u8;
            self.buf[i + 1] = sg as u8;
            self.buf[i + 2] = sr as u8;
            self.buf[i + 3] = sa as u8;
            return;
        }
        let inv = 255 - sa;
        self.buf[i] = (sb + div255(u32::from(self.buf[i]) * inv)).min(255) as u8;
        self.buf[i + 1] = (sg + div255(u32::from(self.buf[i + 1]) * inv)).min(255) as u8;
        self.buf[i + 2] = (sr + div255(u32::from(self.buf[i + 2]) * inv)).min(255) as u8;
        self.buf[i + 3] = (sa + div255(da * inv)).min(255) as u8;
    }

    /// Fast horizontal span fill (hoists premultiplied terms outside the pixel loop).
    #[inline]
    fn fill_span(&mut self, x0: i32, x1: i32, y: i32, c: Rgba) {
        if x0 >= x1 || c.a == 0 || y < 0 || y >= self.height as i32 {
            return;
        }
        let x0 = x0.max(0);
        let x1 = x1.min(self.width as i32);
        if x0 >= x1 {
            return;
        }
        let start = ((y as usize) * (self.width as usize) + (x0 as usize)) * 4;
        let end = ((y as usize) * (self.width as usize) + (x1 as usize)) * 4;
        if end > self.buf.len() {
            return;
        }
        let row = &mut self.buf[start..end];
        if c.a == 255 {
            let px = [c.b, c.g, c.r, 255];
            for dst in row.as_chunks_mut::<4>().0 {
                *dst = px;
            }
            return;
        }
        let sa = u32::from(c.a);
        let sr = div255(u32::from(c.r) * sa);
        let sg = div255(u32::from(c.g) * sa);
        let sb = div255(u32::from(c.b) * sa);
        let inv = 255 - sa;
        let fresh = [sb as u8, sg as u8, sr as u8, sa as u8];
        for dst in row.as_chunks_mut::<4>().0 {
            let da = u32::from(dst[3]);
            if da == 0 {
                *dst = fresh;
            } else {
                dst[0] = (sb + div255(u32::from(dst[0]) * inv)).min(255) as u8;
                dst[1] = (sg + div255(u32::from(dst[1]) * inv)).min(255) as u8;
                dst[2] = (sr + div255(u32::from(dst[2]) * inv)).min(255) as u8;
                dst[3] = (sa + div255(da * inv)).min(255) as u8;
            }
        }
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
            self.fill_span(x0, x1, py, c);
        }
    }

    /// Fill a smooth anti-aliased rounded rectangle using SDF strictly in corner bands.
    pub fn fill_rounded_rect(&mut self, x: i32, y: i32, w: u32, h: u32, radius: f32, c: Rgba) {
        if w == 0 || h == 0 || c.a == 0 {
            return;
        }
        let r = radius.clamp(0.0, (w.min(h) as f32) * 0.5);
        if r <= 0.25 {
            self.fill_rect(x, y, w, h, c);
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w as i32).min(self.width as i32);
        let y1 = (y + h as i32).min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let cx = x as f32 + (w as f32) * 0.5;
        let cy = y as f32 + (h as f32) * 0.5;
        let bx = (w as f32) * 0.5 - r;
        let by = (h as f32) * 0.5 - r;

        let band = (r + 1.0).ceil() as i32;
        let top_end = (y + band).min(y1);
        let bot_start = (y + h as i32 - band).max(top_end);
        let left_end = (x + band).clamp(x0, x1);
        let right_start = (x + w as i32 - band).clamp(left_end, x1);

        for py in y0..y1 {
            if py >= top_end && py < bot_start {
                self.fill_span(x0, x1, py, c);
                continue;
            }
            let dy = (py as f32 + 0.5 - cy).abs() - by;
            for px in x0..left_end {
                let dx = (px as f32 + 0.5 - cx).abs() - bx;
                let cov = sdf_coverage(rounded_box_sdf(dx, dy, r));
                if cov > 0 {
                    self.blend_px(px, py, c, cov);
                }
            }
            if left_end < right_start && dy + 0.5 <= r {
                self.fill_span(left_end, right_start, py, c);
            } else {
                for px in left_end..right_start {
                    let dx = (px as f32 + 0.5 - cx).abs() - bx;
                    let cov = sdf_coverage(rounded_box_sdf(dx, dy, r));
                    if cov > 0 {
                        self.blend_px(px, py, c, cov);
                    }
                }
            }
            for px in right_start..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - bx;
                let cov = sdf_coverage(rounded_box_sdf(dx, dy, r));
                if cov > 0 {
                    self.blend_px(px, py, c, cov);
                }
            }
        }
    }

    /// Draw an anti-aliased rounded rectangle border, skipping the hollow interior.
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
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let cx = x as f32 + (w as f32) * 0.5;
        let cy = y as f32 + (h as f32) * 0.5;
        let bx = (w as f32) * 0.5 - r;
        let by = (h as f32) * 0.5 - r;
        let min_dist = -(thickness + 0.75);

        let edge_band = (thickness + 1.5).ceil() as i32;
        let corner_band = (r + thickness + 1.5).ceil() as i32;
        let h_top_end = y + edge_band;
        let h_bot_start = y + h as i32 - edge_band;
        let c_top_end = y + corner_band;
        let c_bot_start = y + h as i32 - corner_band;

        for py in y0..y1 {
            let dy = (py as f32 + 0.5 - cy).abs() - by;
            let skip_inner = py >= h_top_end && py < h_bot_start;
            if !skip_inner {
                self.stroke_sdf_span(x0, x1, py, dy, cx, bx, r, thickness, min_dist, c);
            } else {
                let side = if py < c_top_end || py >= c_bot_start {
                    corner_band
                } else {
                    edge_band
                };
                let left_end = (x + side).clamp(x0, x1);
                let right_start = (x + w as i32 - side).clamp(left_end, x1);
                self.stroke_sdf_span(x0, left_end, py, dy, cx, bx, r, thickness, min_dist, c);
                self.stroke_sdf_span(right_start, x1, py, dy, cx, bx, r, thickness, min_dist, c);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn stroke_sdf_span(
        &mut self,
        x0: i32,
        x1: i32,
        py: i32,
        dy: f32,
        cx: f32,
        bx: f32,
        r: f32,
        thickness: f32,
        min_dist: f32,
        c: Rgba,
    ) {
        for px in x0..x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - bx;
            let dist = rounded_box_sdf(dx, dy, r);
            if dist <= 0.75 && dist >= min_dist {
                let outer = (0.5 - dist).clamp(0.0, 1.0);
                let inner = (dist + thickness + 0.5).clamp(0.0, 1.0);
                let cov = ((outer * inner) * 255.0).round() as u8;
                if cov > 0 {
                    self.blend_px(px, py, c, cov);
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
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let cx = x as f32 + (w as f32) * 0.5;
        let cy = y as f32 + (h as f32) * 0.5;
        let bx = (w as f32) * 0.5 - r;
        let by = (h as f32) * 0.5 - r;
        let inv_h = 1.0 / (h.max(1) as f32);

        let band = (r + 1.0).ceil() as i32;
        let top_end = (y + band).min(y1);
        let bot_start = (y + h as i32 - band).max(top_end);
        let left_end = (x + band).clamp(x0, x1);
        let right_start = (x + w as i32 - band).clamp(left_end, x1);

        for py in y0..y1 {
            let t = ((py - y) as f32 * inv_h).clamp(0.0, 1.0);
            let sheen = (1.0 - t * 2.2).clamp(0.0, 1.0);
            let row_col = lerp_rgba(pal.surface, pal.surface_top, sheen * 0.65);
            if r <= 0.25 || (py >= top_end && py < bot_start) {
                self.fill_span(x0, x1, py, row_col);
                continue;
            }
            let dy = (py as f32 + 0.5 - cy).abs() - by;
            for px in x0..left_end {
                let dx = (px as f32 + 0.5 - cx).abs() - bx;
                let cov = sdf_coverage(rounded_box_sdf(dx, dy, r));
                if cov > 0 {
                    self.blend_px(px, py, row_col, cov);
                }
            }
            if left_end < right_start && dy + 0.5 <= r {
                self.fill_span(left_end, right_start, py, row_col);
            } else {
                for px in left_end..right_start {
                    let dx = (px as f32 + 0.5 - cx).abs() - bx;
                    let cov = sdf_coverage(rounded_box_sdf(dx, dy, r));
                    if cov > 0 {
                        self.blend_px(px, py, row_col, cov);
                    }
                }
            }
            for px in right_start..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - bx;
                let cov = sdf_coverage(rounded_box_sdf(dx, dy, r));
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
            self.fill_span(x0, x1, py, row_col);
        }
    }

    /// Render a [`ShapedText`] run at `(x, y)` (top-left of line box).
    /// Pre-clips each glyph rectangle once against the canvas bounds and
    /// operates on contiguous destination row slices.
    pub fn draw_shaped(&mut self, x: i32, y: i32, shaped: &ShapedText, color: Rgba) {
        if color.a == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let cw = self.width as i32;
        let ch = self.height as i32;
        let stride = self.width as usize;
        let ca = u32::from(color.a);
        let cr = u32::from(color.r);
        let cg = u32::from(color.g);
        let cb = u32::from(color.b);
        for glyph in &shaped.glyphs {
            let gw = glyph.w as i32;
            let gh = glyph.h as i32;
            if gw <= 0 || gh <= 0 {
                continue;
            }
            let gx = x + glyph.x;
            let gy = y + glyph.y;
            let x0 = gx.max(0);
            let y0 = gy.max(0);
            let x1 = (gx + gw).min(cw);
            let y1 = (gy + gh).min(ch);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let src_x0 = (x0 - gx) as usize;
            let span = (x1 - x0) as usize;
            let gw_u = glyph.w as usize;
            for py in y0..y1 {
                let sy = (py - gy) as usize;
                let cov_start = sy * gw_u + src_x0;
                let dst_start = (py as usize * stride + x0 as usize) * 4;
                let dst_end = dst_start + span * 4;
                if cov_start + span > glyph.coverage.len() || dst_end > self.buf.len() {
                    continue;
                }
                let cov_row = &glyph.coverage[cov_start..cov_start + span];
                let dst_row = &mut self.buf[dst_start..dst_end];
                for (&cov, dst) in cov_row.iter().zip(dst_row.as_chunks_mut::<4>().0) {
                    if cov == 0 {
                        continue;
                    }
                    let sa = if cov == 255 {
                        ca
                    } else {
                        div255(ca * u32::from(cov))
                    };
                    if sa == 0 {
                        continue;
                    }
                    if sa == 255 {
                        *dst = [color.b, color.g, color.r, 255];
                        continue;
                    }
                    let sr = div255(cr * sa);
                    let sg = div255(cg * sa);
                    let sb = div255(cb * sa);
                    let da = u32::from(dst[3]);
                    if da == 0 {
                        *dst = [sb as u8, sg as u8, sr as u8, sa as u8];
                    } else {
                        let inv = 255 - sa;
                        dst[0] = (sb + div255(u32::from(dst[0]) * inv)).min(255) as u8;
                        dst[1] = (sg + div255(u32::from(dst[1]) * inv)).min(255) as u8;
                        dst[2] = (sr + div255(u32::from(dst[2]) * inv)).min(255) as u8;
                        dst[3] = (sa + div255(da * inv)).min(255) as u8;
                    }
                }
            }
        }
    }

    /// Blit a straight-RGBA [`RgbaIcon`] placed at `(x, y)` using pre-clipped
    /// contiguous row slices.
    pub fn blit_icon(&mut self, x: i32, y: i32, icon: &RgbaIcon) {
        let iw = icon.width as i32;
        let ih = icon.height as i32;
        if iw <= 0 || ih <= 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + iw).min(self.width as i32);
        let y1 = (y + ih).min(self.height as i32);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let src_x0 = (x0 - x) as usize;
        let span = (x1 - x0) as usize;
        let iw_u = icon.width as usize;
        let stride = self.width as usize;
        for py in y0..y1 {
            let sy = (py - y) as usize;
            let src_start = (sy * iw_u + src_x0) * 4;
            let src_end = src_start + span * 4;
            let dst_start = (py as usize * stride + x0 as usize) * 4;
            let dst_end = dst_start + span * 4;
            if src_end > icon.rgba.len() || dst_end > self.buf.len() {
                continue;
            }
            let src_row = &icon.rgba[src_start..src_end];
            let dst_row = &mut self.buf[dst_start..dst_end];
            for (src, dst) in src_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0)
            {
                let sa = u32::from(src[3]);
                if sa == 0 {
                    continue;
                }
                if sa == 255 {
                    *dst = [src[2], src[1], src[0], 255];
                    continue;
                }
                let sr = div255(u32::from(src[0]) * sa);
                let sg = div255(u32::from(src[1]) * sa);
                let sb = div255(u32::from(src[2]) * sa);
                let da = u32::from(dst[3]);
                if da == 0 {
                    *dst = [sb as u8, sg as u8, sr as u8, sa as u8];
                } else {
                    let inv = 255 - sa;
                    dst[0] = (sb + div255(u32::from(dst[0]) * inv)).min(255) as u8;
                    dst[1] = (sg + div255(u32::from(dst[1]) * inv)).min(255) as u8;
                    dst[2] = (sr + div255(u32::from(dst[2]) * inv)).min(255) as u8;
                    dst[3] = (sa + div255(da * inv)).min(255) as u8;
                }
            }
        }
    }
}

#[inline(always)]
fn div255(v: u32) -> u32 {
    let t = v + 128;
    (t + (t >> 8)) >> 8
}

#[inline(always)]
fn rounded_box_sdf(dx: f32, dy: f32, r: f32) -> f32 {
    let qx = dx.max(0.0);
    let qy = dy.max(0.0);
    (qx * qx + qy * qy).sqrt() + dx.max(dy).min(0.0) - r
}

#[inline(always)]
pub(crate) fn sdf_coverage(dist: f32) -> u8 {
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
