//! Frosted-glass semantic palettes (dark & light) driven by `AppearanceConfig`.

use config_core::{AppearanceConfig, ThemePreference};

/// Straight (non-premultiplied) RGBA color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Rgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self { a, ..self }
    }

    pub const fn to_rgb(self) -> [u8; 3] {
        [self.r, self.g, self.b]
    }
}

/// Complete semantic color palette for frosted-glass shell surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GlassPalette {
    pub is_light: bool,
    pub blur: bool,
    pub opacity_pct: u8,
    /// Main frosted surface tint (bar / window / popup background).
    pub surface: Rgba,
    /// Slightly lighter top-of-surface sheen for glass depth.
    pub surface_top: Rgba,
    /// Elevated header / card tint inside a glass surface.
    pub surface_elevated: Rgba,
    /// Subtle pill / row fill (idle).
    pub pill_bg: Rgba,
    /// Hovered pill / row fill.
    pub pill_hover: Rgba,
    /// Active / selected pill fill.
    pub pill_active: Rgba,
    /// Outer glass hairline border.
    pub border: Rgba,
    /// Luminous top/inner specular edge highlight.
    pub highlight: Rgba,
    /// Accent color (focus indicator, active underline, primary button).
    pub accent: Rgba,
    /// Soft translucent accent fill (selected chips / rows).
    pub accent_soft: Rgba,
    /// Primary text ink (high contrast on glass).
    pub text: Rgba,
    /// Secondary / muted text ink.
    pub text_muted: Rgba,
    /// Text ink drawn on top of solid accent fills.
    pub text_on_accent: Rgba,
    /// Status indicators.
    pub success: Rgba,
    pub warning: Rgba,
    pub danger: Rgba,
}

impl GlassPalette {
    /// Build a frosted-glass palette from `AppearanceConfig`.
    pub fn from_appearance(cfg: &AppearanceConfig) -> Self {
        Self::from_params(cfg.theme, cfg.opacity, cfg.blur)
    }

    /// Build a frosted-glass palette from explicit `(theme, opacity_pct, blur)`.
    pub fn from_params(theme: ThemePreference, opacity_pct: u8, blur: bool) -> Self {
        let pct = opacity_pct.clamp(30, 100);
        // When blur is disabled and opacity is default-ish, still honor explicit opacity,
        // while keeping solid readability when opacity == 100.
        let alpha = ((u32::from(pct) * 255 + 50) / 100).min(255) as u8;
        let top_alpha = alpha.saturating_add(12);
        let elev_alpha = alpha.saturating_add(18);
        match theme {
            ThemePreference::Light => Self {
                is_light: true,
                blur,
                opacity_pct: pct,
                surface: Rgba::new(242, 246, 252, alpha),
                surface_top: Rgba::new(252, 254, 255, top_alpha),
                surface_elevated: Rgba::new(255, 255, 255, elev_alpha),
                pill_bg: Rgba::new(15, 23, 42, 16),
                pill_hover: Rgba::new(15, 23, 42, 30),
                pill_active: Rgba::new(37, 99, 235, 38),
                border: Rgba::new(15, 23, 42, 42),
                highlight: Rgba::new(255, 255, 255, if blur { 210 } else { 150 }),
                accent: Rgba::rgb(37, 99, 235),
                accent_soft: Rgba::new(37, 99, 235, 200),
                text: Rgba::rgb(17, 24, 39),
                text_muted: Rgba::rgb(71, 85, 105),
                text_on_accent: Rgba::rgb(255, 255, 255),
                success: Rgba::rgb(22, 163, 74),
                warning: Rgba::rgb(217, 119, 6),
                danger: Rgba::rgb(220, 38, 38),
            },
            ThemePreference::Dark | ThemePreference::Auto => Self {
                is_light: false,
                blur,
                opacity_pct: pct,
                surface: Rgba::new(18, 22, 32, alpha),
                surface_top: Rgba::new(30, 38, 54, top_alpha),
                surface_elevated: Rgba::new(26, 32, 46, elev_alpha),
                pill_bg: Rgba::new(255, 255, 255, 18),
                pill_hover: Rgba::new(255, 255, 255, 34),
                pill_active: Rgba::new(96, 165, 250, 52),
                border: Rgba::new(255, 255, 255, if blur { 44 } else { 32 }),
                highlight: Rgba::new(255, 255, 255, if blur { 68 } else { 40 }),
                accent: Rgba::rgb(82, 152, 248),
                accent_soft: Rgba::new(66, 133, 244, 196),
                text: Rgba::rgb(242, 245, 250),
                text_muted: Rgba::rgb(165, 177, 198),
                text_on_accent: Rgba::rgb(255, 255, 255),
                success: Rgba::rgb(74, 222, 128),
                warning: Rgba::rgb(251, 191, 36),
                danger: Rgba::rgb(248, 113, 113),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_respect_opacity_and_blur() {
        let dark = GlassPalette::from_params(ThemePreference::Dark, 75, true);
        assert!(!dark.is_light);
        assert!(dark.blur);
        assert_eq!(dark.surface.a, 191);

        let light = GlassPalette::from_params(ThemePreference::Light, 100, false);
        assert!(light.is_light);
        assert!(!light.blur);
        assert_eq!(light.surface.a, 255);
        assert!(light.surface.r > dark.surface.r);
    }
}
