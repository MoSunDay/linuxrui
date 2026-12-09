//! wl_shm premultiplied `Argb8888` (and legacy `Xrgb8888`) pixel types for Slint's software renderer.
//!
//! Wayland's `wl_shm::Format::Argb8888` stores little-endian premultiplied bytes
//! `[B_premul, G_premul, R_premul, A]`. `ArgbPixel` implements Slint's
//! [`TargetPixel`] directly over the wl_shm mmap so Slint's software renderer
//! outputs true translucent frosted-glass frames with anti-aliased rounded corners
//! and zero extra buffer copies.

use slint::platform::software_renderer::{PremultipliedRgbaColor, TargetPixel};

/// One premultiplied `Argb8888` pixel: `a << 24 | r << 16 | g << 8 | b`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArgbPixel(pub u32);

impl ArgbPixel {
    pub const TRANSPARENT: Self = Self(0);

    #[inline]
    pub fn a(self) -> u32 {
        (self.0 >> 24) & 0xff
    }
    #[inline]
    pub fn r(self) -> u32 {
        (self.0 >> 16) & 0xff
    }
    #[inline]
    pub fn g(self) -> u32 {
        (self.0 >> 8) & 0xff
    }
    #[inline]
    pub fn b(self) -> u32 {
        self.0 & 0xff
    }
}

impl TargetPixel for ArgbPixel {
    /// Premultiplied Porter-Duff source-over composite preserving output alpha.
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        if color.alpha == 0 {
            return;
        }
        if color.alpha == 255 {
            self.0 = 0xff00_0000
                | (u32::from(color.red) << 16)
                | (u32::from(color.green) << 8)
                | u32::from(color.blue);
            return;
        }
        let inv = u32::from(u8::MAX - color.alpha);
        let a = (u32::from(color.alpha) + (self.a() * inv + 127) / 255).min(255);
        let r = (u32::from(color.red) + (self.r() * inv + 127) / 255).min(255);
        let g = (u32::from(color.green) + (self.g() * inv + 127) / 255).min(255);
        let b = (u32::from(color.blue) + (self.b() * inv + 127) / 255).min(255);
        self.0 = (a << 24) | (r << 16) | (g << 8) | b;
    }

    fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        ArgbPixel(0xff00_0000 | (u32::from(red) << 16) | (u32::from(green) << 8) | u32::from(blue))
    }

    fn background() -> Self {
        Self::TRANSPARENT
    }
}

/// Reinterpret a wl_shm mmap as a premultiplied `Argb8888` pixel slice.
pub fn as_argb_slice(bytes: &mut [u8]) -> &mut [ArgbPixel] {
    let pixels = bytes.len() / 4;
    // SAFETY: ArgbPixel is #[repr(transparent)] over u32 (4 bytes, no padding),
    // the wl_shm mmap is page-aligned, and `pixels * 4 <= bytes.len()`.
    unsafe { std::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<ArgbPixel>(), pixels) }
}

/// Legacy opaque Xrgb8888 pixel retained for unit test coverage.
#[allow(dead_code)]
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrgbPixel(pub u32);

#[allow(dead_code)]
impl XrgbPixel {
    #[inline]
    fn r(self) -> u32 {
        (self.0 >> 16) & 0xff
    }
    #[inline]
    fn g(self) -> u32 {
        (self.0 >> 8) & 0xff
    }
    #[inline]
    fn b(self) -> u32 {
        self.0 & 0xff
    }
}

impl TargetPixel for XrgbPixel {
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let keep = u32::from(u8::MAX - color.alpha);
        let r = (self.r() * keep / 255 + u32::from(color.red)) as u8;
        let g = (self.g() * keep / 255 + u32::from(color.green)) as u8;
        let b = (self.b() * keep / 255 + u32::from(color.blue)) as u8;
        self.0 = 0xff00_0000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
    }

    fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        XrgbPixel(0xff00_0000 | (u32::from(red) << 16) | (u32::from(green) << 8) | u32::from(blue))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argb_preserves_translucency_for_compositor_blur() {
        let mut p = ArgbPixel::TRANSPARENT;
        p.blend(PremultipliedRgbaColor {
            red: 14,
            green: 17,
            blue: 25,
            alpha: 199,
        });
        assert_eq!(p.a(), 199);
        assert_eq!(p.r(), 14);
        assert_eq!(p.g(), 17);
        assert_eq!(p.b(), 25);
        // Little-endian wire layout: [B, G, R, A]
        assert_eq!(p.0.to_le_bytes(), [25, 17, 14, 199]);
    }

    #[test]
    fn blend_composites_opaque_and_transparent_sources() {
        let mut p = XrgbPixel::from_rgb(20, 20, 20);
        p.blend(PremultipliedRgbaColor {
            red: 0,
            green: 0,
            blue: 0,
            alpha: 0,
        });
        assert_eq!(p, XrgbPixel::from_rgb(20, 20, 20));
        p.blend(PremultipliedRgbaColor {
            red: 200,
            green: 10,
            blue: 5,
            alpha: 255,
        });
        assert_eq!(p, XrgbPixel::from_rgb(200, 10, 5));
    }

    #[test]
    fn argb_slice_cast_roundtrips() {
        let mut bytes = [0u8; 12];
        let pixels = as_argb_slice(&mut bytes);
        assert_eq!(pixels.len(), 3);
        pixels[1] = ArgbPixel::from_rgb(1, 2, 3);
        assert_eq!(&bytes[4..8], &[3, 2, 1, 0xff]);
    }
}
