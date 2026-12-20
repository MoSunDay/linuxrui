//! Pure bridge mapping `config-core` + `glass-ui` appearance & font settings
//! into `xconsoler-cui`'s [`CuiTheme`] and [`CuiFontStack`].

use std::path::{Path, PathBuf};

use config_core::{AppearanceConfig, Config, ThemePreference};
use glass_ui::fonts::pick_fonts_for_pair;
use glass_ui::palette::{GlassPalette, Rgba as GlassRgba};
use xconsoler_cui::{
    discover_font_paths, from_font_paths, rgb, rgba, system_font_dirs, typography_from_pt,
    CuiFontStack, CuiPalette, CuiTheme, Rgba,
};

/// UI language preference resolved from environment locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLocale {
    ZhCn,
    EnUs,
}

/// Detect whether the active session prefers Simplified Chinese or English.
pub fn detect_locale(env_lang: Option<&str>) -> UiLocale {
    match env_lang {
        Some(tag) if tag.to_ascii_lowercase().starts_with("zh") => UiLocale::ZhCn,
        _ => UiLocale::EnUs,
    }
}

/// Load `config.toml` safely; missing or corrupt files gracefully fall back to
/// the default dark frosted-glass configuration without blocking startup.
pub fn load_config_safe(path: Option<&Path>) -> Config {
    let resolved = path
        .map(Path::to_path_buf)
        .or_else(config_core::io::default_path);
    resolved
        .and_then(|p| config_core::io::load(&p).ok())
        .unwrap_or_default()
}

/// Lift surface opacity floor when compositor blur is disabled so CUI text
/// stays crisp and legible over busy wallpapers.
pub fn effective_opacity(opacity: u8, blur: bool, is_light: bool) -> u8 {
    let clamped = opacity.clamp(45, 100);
    if blur {
        if is_light {
            clamped.max(58)
        } else {
            clamped.max(50)
        }
    } else if is_light {
        clamped.max(92)
    } else {
        clamped.max(90)
    }
}

fn map_rgba(c: GlassRgba) -> Rgba {
    rgba(c.r, c.g, c.b, c.a)
}

/// Pure mapping from `config-core::Config` -> `xconsoler_cui::CuiTheme` using
/// `glass-ui::palette::GlassPalette` semantic luminance bounds.
pub fn cui_theme_from_config(cfg: &Config) -> CuiTheme {
    cui_theme_from_appearance(&cfg.appearance)
}

/// Pure mapping from `AppearanceConfig` -> `xconsoler_cui::CuiTheme`.
pub fn cui_theme_from_appearance(ap: &AppearanceConfig) -> CuiTheme {
    let is_light = matches!(ap.theme, ThemePreference::Light);
    let eff_opacity = effective_opacity(ap.opacity, ap.blur, is_light);
    let gp = GlassPalette::from_params(ap.theme, eff_opacity, ap.blur);
    let input_a = gp.surface.a.saturating_add(if is_light { 18 } else { 24 });

    let palette = CuiPalette {
        is_light: gp.is_light,
        blur: gp.blur,
        opacity_pct: gp.opacity_pct,
        surface: map_rgba(gp.surface),
        surface_top: map_rgba(gp.surface_top),
        surface_input: if is_light {
            rgba(255, 255, 255, input_a)
        } else {
            rgba(12, 16, 24, input_a)
        },
        row_hover: map_rgba(gp.pill_hover),
        row_selected: map_rgba(gp.pill_active),
        border: map_rgba(gp.border),
        highlight: map_rgba(gp.highlight),
        divider: if is_light {
            rgba(15, 23, 42, 24)
        } else {
            rgba(255, 255, 255, 22)
        },
        accent: map_rgba(gp.accent),
        accent_soft: if is_light {
            rgba(gp.accent.r, gp.accent.g, gp.accent.b, 36)
        } else {
            rgba(gp.accent.r, gp.accent.g, gp.accent.b, 52)
        },
        text: map_rgba(gp.text),
        text_secondary: if is_light {
            rgb(51, 65, 85)
        } else {
            rgb(198, 208, 224)
        },
        text_muted: map_rgba(gp.text_muted),
        cursor: if is_light {
            map_rgba(gp.accent)
        } else {
            rgb(147, 197, 253)
        },
        ime_underline: if is_light {
            rgb(124, 58, 237)
        } else {
            rgb(192, 132, 252)
        },
        ok: map_rgba(gp.success),
        warn: map_rgba(gp.warning),
        err: map_rgba(gp.danger),
    };

    CuiTheme {
        palette,
        typo: typography_from_pt(ap.font_size_pt, ap.corner_radius_px as f32),
    }
}

/// Build a [`CuiFontStack`] prioritizing CUI monospace faces (including
/// `appearance.font_mono_family`) with `glass-ui`'s `(ui_font, cjk_font)` pair
/// using a single deduplicated path list (zero throwaway `FontStack` or
/// `fc-list` forks, capped to 1 primary + 1 CJK + 1 fallback per role).
pub fn font_stack_from_config(cfg: &Config) -> CuiFontStack {
    let ap = &cfg.appearance;
    let dirs = system_font_dirs();
    let (mono_paths, ui_paths) = crate::app_cache::load_or_discover_font_paths(
        &dirs,
        &ap.font_family,
        &ap.font_cjk_family,
        &ap.font_mono_family,
        || resolve_font_paths(&dirs, ap),
    );
    let mono_refs: Vec<&Path> = mono_paths.iter().map(PathBuf::as_path).collect();
    let ui_refs: Vec<&Path> = ui_paths.iter().map(PathBuf::as_path).collect();
    from_font_paths(&mono_refs, &ui_refs)
}

fn resolve_font_paths(dirs: &[PathBuf], ap: &AppearanceConfig) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (sys_mono, sys_ui) = discover_font_paths(dirs);
    let glass_ui_paths = pick_fonts_for_pair(dirs, &ap.font_family, &ap.font_cjk_family);

    let mut mono_paths: Vec<PathBuf> = Vec::with_capacity(3);
    let mono_needle: String = ap
        .font_mono_family
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if !mono_needle.is_empty() {
        for p in &sys_mono {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if name.contains(&mono_needle) && !mono_paths.contains(p) {
                mono_paths.push(p.clone());
                break;
            }
        }
    }
    for p in &sys_mono {
        if !mono_paths.contains(p) {
            mono_paths.push(p.clone());
            if mono_paths.len() >= 3 {
                break;
            }
        }
    }

    // Prefer glass-ui's configured UI/CJK fonts first, capped to 3 files and
    // sharing the same CJK `.ttc` path when already present in `mono_paths`.
    let mut ui_paths: Vec<PathBuf> = Vec::with_capacity(3);
    for p in glass_ui_paths.iter().chain(sys_ui.iter()) {
        if !ui_paths.contains(p) {
            // Avoid loading a second multi-10MB NotoSansCJK variant when mono already holds one.
            let is_cjk = p
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.contains("NotoSansCJK") || n.contains("PingFang"));
            if is_cjk {
                if let Some(existing_cjk) = mono_paths.iter().find(|m| {
                    m.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| n.contains("NotoSansCJK") || n.contains("PingFang"))
                }) {
                    if !ui_paths.contains(existing_cjk) {
                        ui_paths.push(existing_cjk.clone());
                    }
                    continue;
                }
            }
            ui_paths.push(p.clone());
            if ui_paths.len() >= 3 {
                break;
            }
        }
    }

    (mono_paths, ui_paths)
}

/// Compare whether two `AppearanceConfig` snapshots require rebuilding fonts.
pub fn fonts_changed(a: &AppearanceConfig, b: &AppearanceConfig) -> bool {
    a.font_family != b.font_family
        || a.font_cjk_family != b.font_cjk_family
        || a.font_mono_family != b.font_mono_family
}

#[cfg(test)]
mod tests {
    use super::*;
    use xconsoler_cui::contrast_ratio;

    #[test]
    fn dark_light_and_noblur_configs_preserve_wcag_contrast() {
        let cases = [
            (ThemePreference::Dark, 78, true, 12, 12),
            (ThemePreference::Light, 85, true, 12, 10),
            (ThemePreference::Dark, 50, false, 14, 8),
            (ThemePreference::Light, 50, false, 10, 6),
        ];
        for (pref, op, blur, pt, rad) in cases {
            let mut cfg = Config::default();
            cfg.appearance.theme = pref;
            cfg.appearance.opacity = op;
            cfg.appearance.blur = blur;
            cfg.appearance.font_size_pt = pt;
            cfg.appearance.corner_radius_px = rad;

            let theme = cui_theme_from_config(&cfg);
            let p = theme.palette;
            assert!(contrast_ratio(p.text, p.surface) >= 7.0);
            assert!(contrast_ratio(p.text, p.surface_input) >= 7.0);
            assert!(contrast_ratio(p.text_muted, p.surface) >= 4.0);
            assert!(contrast_ratio(p.accent, p.surface) >= 4.2);
            if !blur {
                assert!(p.opacity_pct >= 90, "no-blur must lift opacity floor");
            }
        }
    }

    #[test]
    fn missing_or_corrupt_config_falls_back_gracefully() {
        let dir = std::env::temp_dir().join(format!("m0-xc-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let missing = dir.join("absent.toml");
        assert_eq!(load_config_safe(Some(&missing)), Config::default());

        let corrupt = dir.join("corrupt.toml");
        std::fs::write(&corrupt, "schema_version = \"broken\" [[[").unwrap();
        assert_eq!(load_config_safe(Some(&corrupt)), Config::default());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn locale_and_font_stack_bridge_resolve_cleanly() {
        assert_eq!(detect_locale(Some("zh_CN.UTF-8")), UiLocale::ZhCn);
        assert_eq!(detect_locale(Some("en_US.UTF-8")), UiLocale::EnUs);
        assert_eq!(detect_locale(None), UiLocale::EnUs);

        let cfg = Config::default();
        let stack = font_stack_from_config(&cfg);
        assert!(xconsoler_cui::measure_text(&stack, "微信 Firefox", 16, xconsoler_cui::FontRole::Mono) > 0);
    }
}
