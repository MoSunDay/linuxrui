//! wl_shm Xrgb8888 pixel type for Slint's software renderer.
//!
//! The renderer draws into `&mut [P: TargetPixel]`; our backing store is a
//! wl_shm pool in Xrgb8888 (little-endian: B, G, R, X). A transparent
//! `u32` wrapper whose in-memory layout is exactly that format lets the
//! renderer write the mmap directly with zero copies.

use slint::platform::software_renderer::{PremultipliedRgbaColor, TargetPixel};

/// One Xrgb8888 pixel: `0xFF << 24 | r << 16 | g << 8 | b`.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XrgbPixel(pub u32);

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
    /// Composite a premultiplied source color over this opaque pixel.
    fn blend(&mut self, color: PremultipliedRgbaColor) {
        let keep = (u8::MAX - color.alpha) as u32;
        let r = (self.r() * keep / 255 + color.red as u32) as u8;
        let g = (self.g() * keep / 255 + color.green as u32) as u8;
        let b = (self.b() * keep / 255 + color.blue as u32) as u8;
        self.0 = 0xff00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
    }

    fn from_rgb(red: u8, green: u8, blue: u8) -> Self {
        XrgbPixel(0xff00_0000 | ((red as u32) << 16) | ((green as u32) << 8) | blue as u32)
    }
}

/// Reinterpret a wl_shm mmap as an Xrgb8888 pixel slice.
///
/// # Safety
/// The pool mmap is page aligned (u32 aligned) and its length is always a
/// whole number of 4-byte pixels; the caller must pass `len == bytes / 4`.
pub fn as_xrgb_slice(bytes: &mut [u8]) -> &mut [XrgbPixel] {
    let pixels = bytes.len() / 4;
    // SAFETY: XrgbPixel is #[repr(transparent)] over u32 (4 bytes, no
    // padding), the mmap pointer is page aligned, and `pixels * 4 <= len`.
    unsafe { std::slice::from_raw_parts_mut(bytes.as_mut_ptr().cast::<XrgbPixel>(), pixels) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_rgb_lays_out_b_g_r_x_in_memory() {
        let p = XrgbPixel::from_rgb(0x11, 0x22, 0x33);
        assert_eq!(p.0.to_le_bytes(), [0x33, 0x22, 0x11, 0xff]);
    }

    #[test]
    fn blend_composites_opaque_and_transparent_sources() {
        let mut p = XrgbPixel::from_rgb(20, 20, 20);
        // Fully transparent source leaves the destination untouched.
        p.blend(PremultipliedRgbaColor {
            red: 0,
            green: 0,
            blue: 0,
            alpha: 0,
        });
        assert_eq!(p, XrgbPixel::from_rgb(20, 20, 20));
        // Fully opaque source replaces the destination.
        p.blend(PremultipliedRgbaColor {
            red: 200,
            green: 10,
            blue: 5,
            alpha: 255,
        });
        assert_eq!(p, XrgbPixel::from_rgb(200, 10, 5));
        // Half-transparent premultiplied source: dst*0.5 + src (src premul).
        let mut q = XrgbPixel::from_rgb(100, 100, 100);
        q.blend(PremultipliedRgbaColor {
            red: 50,
            green: 50,
            blue: 50,
            alpha: 128,
        });
        let expect_r = 100u32 * (255 - 128) / 255 + 50;
        assert_eq!(q.r(), expect_r);
    }

    #[test]
    fn slice_cast_roundtrips() {
        let mut bytes = [0u8; 12];
        let pixels = as_xrgb_slice(&mut bytes);
        assert_eq!(pixels.len(), 3);
        pixels[1] = XrgbPixel::from_rgb(1, 2, 3);
        assert_eq!(&bytes[4..8], &[3, 2, 1, 0xff]);
    }
}
