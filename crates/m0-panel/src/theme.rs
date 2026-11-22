//! Theme tokens for the panel chrome (T5.1).
//!
//! Colors used to be hardcoded constants inside `render.rs`; they now
//! derive from the user's `appearance.theme` preference loaded through
//! config-core at startup. One [`Palette`] feeds every paint path (bar,
//! tray-menu popup, notification popup), so a single config write flips
//! the whole shell chrome for the pixel audits to see.

use config_core::ThemePreference;

/// Every color a paint path needs, as plain RGB triples (no alpha — the
/// panel draws opaque XRGB8888).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Bar / card background.
    pub bg: [u8; 3],
    /// Accent strip, borders, hover bands and tray ink (#36689e, shared
    /// by both themes so audits can find it either way).
    pub accent: [u8; 3],
    /// Primary text ink.
    pub text: [u8; 3],
    /// Secondary text ink (clock, disabled rows).
    pub dim: [u8; 3],
}

/// Dark palette: the shipped m0-prototype chrome (#16181d background,
/// #36689e accent, #e8eaf0 text, #8c919b dim). Byte-identical to the
/// constants render.rs hardcoded through M2, so existing audits hold.
pub const DARK: Palette = Palette {
    bg: [22, 24, 29],
    accent: [54, 104, 158],
    text: [232, 234, 240],
    dim: [140, 145, 155],
};

/// Light palette (#f5f6f8 background, dark ink #1d2126, #5b616c dim).
pub const LIGHT: Palette = Palette {
    bg: [245, 246, 248],
    accent: [54, 104, 158],
    text: [29, 33, 38],
    dim: [91, 97, 108],
};

/// Map a theme preference to a concrete palette.
///
/// `Auto` resolves to Dark on purpose: headless M0 sessions have no
/// xdg-desktop-portal color-scheme source to ask, and the panel never
/// blocks on one — falling back to the deterministic dark chrome keeps
/// the M2 harness audits (and any dark-room default) stable until a
/// portal listener exists.
pub fn from_preference(pref: ThemePreference) -> Palette {
    match pref {
        ThemePreference::Dark | ThemePreference::Auto => DARK,
        ThemePreference::Light => LIGHT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use config_core::ThemePreference;

    #[test]
    fn dark_keeps_the_m2_harness_colors() {
        let p = from_preference(ThemePreference::Dark);
        assert_eq!(p, DARK);
        assert_eq!(p.bg, [22, 24, 29]);
        assert_eq!(p.accent, [54, 104, 158]);
        assert_eq!(p.text, [232, 234, 240]);
        assert_eq!(p.dim, [140, 145, 155]);
    }

    #[test]
    fn auto_resolves_to_dark_headless_default() {
        // No portal in a headless session; Auto must stay deterministic.
        assert_eq!(from_preference(ThemePreference::Auto), DARK);
    }

    #[test]
    fn light_swaps_background_and_ink() {
        let p = from_preference(ThemePreference::Light);
        assert_eq!(p.bg, [245, 246, 248]);
        assert_eq!(p.accent, [54, 104, 158]);
        assert_eq!(p.text, [29, 33, 38]);
        assert_eq!(p.dim, [91, 97, 108]);
    }

    #[test]
    fn light_and_dark_backgrounds_are_distinguishable() {
        // The audits tell the themes apart by the strip background; a
        // regression that collapsed the two would silently pass pixels.
        assert_ne!(LIGHT.bg, DARK.bg);
        assert!(LIGHT.bg.iter().zip(DARK.bg.iter()).all(|(l, d)| l > d));
    }
}
