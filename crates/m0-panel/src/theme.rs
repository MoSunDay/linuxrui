//! Theme tokens for the frosted-glass panel chrome.
//!
//! Wraps [`glass_ui::palette::GlassPalette`] while preserving the legacy RGB
//! [`Palette`] fields used by existing unit assertions.

use config_core::{AppearanceConfig, ThemePreference};
use glass_ui::palette::GlassPalette;

/// Legacy RGB palette view (retained for unit-test compatibility).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: [u8; 3],
    pub accent: [u8; 3],
    pub text: [u8; 3],
    pub dim: [u8; 3],
}

pub const DARK: Palette = Palette {
    bg: [22, 24, 29],
    accent: [54, 104, 158],
    text: [232, 234, 240],
    dim: [140, 145, 155],
};

pub const LIGHT: Palette = Palette {
    bg: [245, 246, 248],
    accent: [54, 104, 158],
    text: [29, 33, 38],
    dim: [91, 97, 108],
};

pub fn from_preference(pref: ThemePreference) -> Palette {
    match pref {
        ThemePreference::Dark | ThemePreference::Auto => DARK,
        ThemePreference::Light => LIGHT,
    }
}

/// Build the full frosted-glass palette from `AppearanceConfig`.
pub fn glass_from_config(cfg: &AppearanceConfig) -> GlassPalette {
    GlassPalette::from_appearance(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_distinguishable() {
        assert_eq!(from_preference(ThemePreference::Dark), DARK);
        assert_eq!(from_preference(ThemePreference::Auto), DARK);
        assert_eq!(from_preference(ThemePreference::Light), LIGHT);
        assert_ne!(LIGHT.bg, DARK.bg);
    }

    #[test]
    fn glass_palette_tracks_opacity_and_theme() {
        let cfg = AppearanceConfig {
            theme: ThemePreference::Light,
            opacity: 72,
            blur: true,
            ..Default::default()
        };
        let g = glass_from_config(&cfg);
        assert!(g.is_light);
        assert!(g.blur);
        assert_eq!(g.opacity_pct, 72);
    }
}
