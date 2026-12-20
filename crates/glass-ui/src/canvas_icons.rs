//! Geometric vector icon & line-segment primitives for [`crate::canvas::Canvas`].

use crate::canvas::{sdf_coverage, Canvas};
use crate::palette::Rgba;

impl<'a> Canvas<'a> {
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
                let in_top_gap = dy < 0.0 && dx.abs() < radius * 0.45;
                if !in_top_gap && ring < thick {
                    let cov = (((thick - ring) / 1.0).clamp(0.0, 1.0) * 255.0) as u8;
                    self.blend_px(px, py, color, cov);
                }
            }
        }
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
        self.fill_rect(
            x + s / 6,
            y + s * 3 / 8,
            (s / 5).max(2) as u32,
            (s / 4).max(4) as u32,
            color,
        );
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
        let inv_len2 = 1.0 / (vx * vx + vy * vy).max(1e-6);
        let half = width * 0.5;
        for py in min_y.max(0)..max_y.min(self.height as i32) {
            for px in min_x.max(0)..max_x.min(self.width as i32) {
                let wx = px as f32 + 0.5 - x0;
                let wy = py as f32 + 0.5 - y0;
                let t = ((wx * vx + wy * vy) * inv_len2).clamp(0.0, 1.0);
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
