//! System-wide frosted-glass theme synchronization helpers (GTK3, GTK4/libadwaita,
//! Wayfire decorations, `foot`, and `terminator-rust`) driven by `AppearanceConfig`.

use config_core::{AppearanceConfig, ThemePreference};

pub const DARK_GTK_THEME: &str = "M0-Glass-Dark";
pub const LIGHT_GTK_THEME: &str = "M0-Glass-Light";

const BLOCK_BEGIN: &str = "/* BEGIN M0-GLASS-THEME */";
const BLOCK_END: &str = "/* END M0-GLASS-THEME */";

/// Effective system GTK3/GTK4 frosted-glass theme name.
pub fn gtk_theme_name(dark: bool) -> &'static str {
    if dark {
        DARK_GTK_THEME
    } else {
        LIGHT_GTK_THEME
    }
}

/// Effective fractional window background alpha (`0.30..=1.00`).
/// When `blur` is disabled, falls back to solid (`1.00`) so windows stay crisp without blur.
pub fn effective_alpha(cfg: &AppearanceConfig) -> f32 {
    if !cfg.blur {
        return 1.0;
    }
    (cfg.opacity.clamp(30, 100) as f32) / 100.0
}

/// Wayfire `[decoration]` `(active_color, inactive_color)` in Wayfire `\#rrggbbaa` hex.
/// Uses true translucent frosted-glass alpha so Wayfire's Kawase blur shines right
/// through every window titlebar (matching macOS / KDE liquid glass).
pub fn wayfire_decoration_colors(cfg: &AppearanceConfig) -> (String, String) {
    let dark = !matches!(cfg.theme, ThemePreference::Light);
    if !cfg.blur {
        return if dark {
            ("\\#181e2dff".to_string(), "\\#141926ff".to_string())
        } else {
            ("\\#465878ff".to_string(), "\\#5f7090ff".to_string())
        };
    }
    let alpha = effective_alpha(cfg);
    let active_a = if cfg.opacity >= 100 {
        255
    } else {
        ((alpha * 0.85).clamp(0.24, 0.96) * 255.0).round() as u8
    };
    let inactive_a = if cfg.opacity >= 100 {
        255
    } else {
        ((alpha * 0.72).clamp(0.20, 0.90) * 255.0).round() as u8
    };
    if dark {
        (
            format!("\\#141926{active_a:02x}"),
            format!("\\#111520{inactive_a:02x}"),
        )
    } else {
        // Wayfire 0.9 renders titlebar text in white, so Light mode uses translucent
        // cool frosted slate glass to keep title text and buttons crisp and readable.
        (
            format!("\\#3b4e70{active_a:02x}"),
            format!("\\#4f6282{inactive_a:02x}"),
        )
    }
}

/// Wayfire `[window-rules]` rule applying system-wide frosted-glass translucency
/// to every application window (excluding native-alpha shells/terminals, video
/// players, and WeChat/WeChatAppEx XWayland content windows whose text/images
/// wash out under translucent blur).
pub fn wayfire_glass_alpha_rule(cfg: &AppearanceConfig) -> String {
    let win_alpha = if !cfg.blur || cfg.opacity >= 100 {
        1.0
    } else {
        (0.45 + effective_alpha(cfg) * 0.55).clamp(0.55, 0.99)
    };
    format!(
        "on created if type is \"toplevel\" & !(app_id is \"foot\" | app_id is \"m0-settings\" | app_id is \"m0-launcher\" | app_id is \"terminator-rust\" | app_id is \"mpv\" | app_id is \"vlc\" | app_id is \"wechat\" | app_id is \"WeChatAppEx\" | app_id is \"WeChatAppEx.real\") then set alpha {win_alpha:.2}"
    )
}

/// `foot.ini` `[colors]` `(alpha, background_hex, foreground_hex)` values.
pub fn foot_glass_colors(cfg: &AppearanceConfig) -> (String, &'static str, &'static str) {
    let dark = !matches!(cfg.theme, ThemePreference::Light);
    let alpha = format!("{:.2}", effective_alpha(cfg));
    if dark {
        (alpha, "121620", "f0f4fa")
    } else {
        (alpha, "f4f7fd", "161d2b")
    }
}

/// Replace or append the managed `M0-GLASS-THEME` block inside a user CSS file,
/// preserving any unrelated user or XFCE rules outside the markers verbatim.
pub fn splice_managed_css(existing: &str, block_body: &str) -> String {
    let managed = format!("{BLOCK_BEGIN}\n{block_body}\n{BLOCK_END}");
    if let (Some(start), Some(end)) = (existing.find(BLOCK_BEGIN), existing.find(BLOCK_END)) {
        if end >= start {
            let after_end = end + BLOCK_END.len();
            let before = existing[..start].trim_end();
            let after = existing[after_end..].trim_start();
            let mut out = String::new();
            if !before.is_empty() {
                out.push_str(before);
                out.push_str("\n\n");
            }
            out.push_str(&managed);
            if !after.is_empty() {
                out.push_str("\n\n");
                out.push_str(after);
            }
            out.push('\n');
            return out;
        }
    }
    let trimmed = existing.trim();
    if trimmed.is_empty() {
        format!("{managed}\n")
    } else {
        format!("{trimmed}\n\n{managed}\n")
    }
}

/// Build the managed GTK 3 dynamic glass opacity/tint override block for `~/.config/gtk-3.0/gtk.css`.
pub fn build_gtk3_glass_block(cfg: &AppearanceConfig) -> String {
    let dark = !matches!(cfg.theme, ThemePreference::Light);
    let a = effective_alpha(cfg);
    let glass = cfg.blur && cfg.opacity < 100;
    let a_chrome = if glass {
        (a - 0.08).clamp(0.24, 0.96)
    } else {
        1.0
    };
    let a_chrome_bg = if glass {
        (a - 0.14).clamp(0.20, 0.92)
    } else {
        1.0
    };
    let a_side = if glass {
        (a - 0.08).clamp(0.24, 0.96)
    } else {
        1.0
    };
    let a_view = if glass {
        (a - 0.10).clamp(0.24, 0.95)
    } else {
        1.0
    };
    let a_surf = if glass {
        (a - 0.02).clamp(0.28, 0.98)
    } else {
        1.0
    };
    if dark {
        format!(
            "@define-color m0_glass_bg rgba(18, 23, 34, {a:.2});\n\
             @define-color m0_glass_chrome rgba(14, 19, 29, {a_chrome:.2});\n\
             @define-color m0_glass_chrome_backdrop rgba(14, 19, 29, {a_chrome_bg:.2});\n\
             @define-color m0_glass_sidebar rgba(15, 20, 31, {a_side:.2});\n\
             @define-color m0_glass_view rgba(22, 28, 41, {a_view:.2});\n\
             @define-color m0_glass_surface rgba(30, 38, 56, {a_surf:.2});"
        )
    } else {
        format!(
            "@define-color m0_glass_bg rgba(244, 247, 253, {a:.2});\n\
             @define-color m0_glass_chrome rgba(236, 241, 250, {a_chrome:.2});\n\
             @define-color m0_glass_chrome_backdrop rgba(236, 241, 250, {a_chrome_bg:.2});\n\
             @define-color m0_glass_sidebar rgba(232, 238, 249, {a_side:.2});\n\
             @define-color m0_glass_view rgba(250, 252, 255, {a_view:.2});\n\
             @define-color m0_glass_surface rgba(255, 255, 255, {a_surf:.2});"
        )
    }
}

/// Build the managed GTK 4 / libadwaita glass block for `~/.config/gtk-4.0/gtk.css`.
pub fn build_gtk4_glass_block(cfg: &AppearanceConfig) -> String {
    let dark = !matches!(cfg.theme, ThemePreference::Light);
    let a = effective_alpha(cfg);
    let glass = cfg.blur && cfg.opacity < 100;
    let a_chrome = if glass {
        (a - 0.08).clamp(0.24, 0.96)
    } else {
        1.0
    };
    let a_chrome_bg = if glass {
        (a - 0.14).clamp(0.20, 0.92)
    } else {
        1.0
    };
    let a_side = if glass {
        (a - 0.08).clamp(0.24, 0.96)
    } else {
        1.0
    };
    let a_view = if glass {
        (a - 0.10).clamp(0.24, 0.95)
    } else {
        1.0
    };
    let a_pop = if glass { (a + 0.06).min(0.98) } else { 1.0 };
    if dark {
        format!(
            "@define-color window_bg_color rgba(18, 23, 34, {a:.2});\n\
             @define-color window_fg_color #f2f5fa;\n\
             @define-color view_bg_color rgba(22, 28, 41, {a_view:.2});\n\
             @define-color view_fg_color #f2f5fa;\n\
             @define-color headerbar_bg_color rgba(14, 19, 29, {a_chrome:.2});\n\
             @define-color headerbar_fg_color #f2f5fa;\n\
             @define-color headerbar_backdrop_color rgba(14, 19, 29, {a_chrome_bg:.2});\n\
             @define-color sidebar_bg_color rgba(15, 20, 31, {a_side:.2});\n\
             @define-color sidebar_fg_color #f2f5fa;\n\
             @define-color popover_bg_color rgba(16, 21, 33, {a_pop:.2});\n\
             @define-color popover_fg_color #f2f5fa;\n\
             @define-color accent_bg_color #5298f8;\n\
             window.background, dialog.background {{ background-color: @window_bg_color; }}"
        )
    } else {
        format!(
            "@define-color window_bg_color rgba(244, 247, 253, {a:.2});\n\
             @define-color window_fg_color #141a26;\n\
             @define-color view_bg_color rgba(250, 252, 255, {a_view:.2});\n\
             @define-color view_fg_color #141a26;\n\
             @define-color headerbar_bg_color rgba(236, 241, 250, {a_chrome:.2});\n\
             @define-color headerbar_fg_color #141a26;\n\
             @define-color headerbar_backdrop_color rgba(236, 241, 250, {a_chrome_bg:.2});\n\
             @define-color sidebar_bg_color rgba(232, 238, 249, {a_side:.2});\n\
             @define-color sidebar_fg_color #141a26;\n\
             @define-color popover_bg_color rgba(246, 249, 255, {a_pop:.2});\n\
             @define-color popover_fg_color #141a26;\n\
             @define-color accent_bg_color #296ce0;\n\
             window.background, dialog.background {{ background-color: @window_bg_color; }}"
        )
    }
}

/// Losslessly update a numeric JSON field (e.g. `"font_size"` or `"opacity"`) in-place.
pub fn replace_json_number(existing: &str, key: &str, formatted_val: &str) -> String {
    let needle = format!("\"{key}\"");
    let mut out = String::with_capacity(existing.len() + 16);
    let mut rest = existing;
    while let Some(pos) = rest.find(&needle) {
        out.push_str(&rest[..pos + needle.len()]);
        let after_key = &rest[pos + needle.len()..];
        let Some(colon) = after_key.find(':') else {
            rest = after_key;
            break;
        };
        let ws_after = &after_key[colon + 1..];
        let leading_ws_len = ws_after.len() - ws_after.trim_start().len();
        let num_start = &ws_after[leading_ws_len..];
        let num_len = num_start
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        if num_len == 0 {
            out.push_str(&after_key[..colon + 1]);
            rest = ws_after;
            continue;
        }
        out.push_str(&after_key[..colon + 1 + leading_ws_len]);
        out.push_str(formatted_val);
        rest = &num_start[num_len..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splice_managed_css_preserves_other_rules_and_is_idempotent() {
        let orig = "#XfcePanelWindow { font-size: 9pt; }\n";
        let cfg = AppearanceConfig {
            theme: ThemePreference::Dark,
            opacity: 76,
            blur: true,
            ..AppearanceConfig::default()
        };
        let first = splice_managed_css(orig, &build_gtk3_glass_block(&cfg));
        assert!(first.contains("#XfcePanelWindow"));
        assert!(first.contains("rgba(18, 23, 34, 0.76)"));
        let second = splice_managed_css(&first, &build_gtk3_glass_block(&cfg));
        assert_eq!(first, second);
    }

    #[test]
    fn blur_off_uses_opaque_alpha_everywhere() {
        let cfg = AppearanceConfig {
            theme: ThemePreference::Light,
            opacity: 72,
            blur: false,
            ..AppearanceConfig::default()
        };
        assert_eq!(effective_alpha(&cfg), 1.0);
        assert_eq!(gtk_theme_name(false), LIGHT_GTK_THEME);
        let (alpha, bg, _) = foot_glass_colors(&cfg);
        assert_eq!(alpha, "1.00");
        assert_eq!(bg, "f4f7fd");
    }

    #[test]
    fn full_opacity_range_from_30_to_100_propagates_without_artificial_clamps() {
        let sheer = AppearanceConfig {
            opacity: 35,
            blur: true,
            ..AppearanceConfig::default()
        };
        assert!((effective_alpha(&sheer) - 0.35).abs() < 0.001);
        assert!(build_gtk3_glass_block(&sheer).contains("rgba(18, 23, 34, 0.35)"));
        assert!(wayfire_glass_alpha_rule(&sheer).contains("set alpha 0.64"));

        let solid = AppearanceConfig {
            opacity: 100,
            blur: true,
            ..AppearanceConfig::default()
        };
        assert_eq!(effective_alpha(&solid), 1.0);
        assert!(wayfire_glass_alpha_rule(&solid).contains("set alpha 1.00"));
        assert!(build_gtk4_glass_block(&solid).contains("rgba(18, 23, 34, 1.00)"));
    }

    #[test]
    fn wayfire_glass_alpha_rule_excludes_wechat_content_windows() {
        let cfg = AppearanceConfig::default();
        let rule = wayfire_glass_alpha_rule(&cfg);
        assert!(rule.contains("app_id is \"wechat\""));
        assert!(rule.contains("app_id is \"WeChatAppEx\""));
        assert!(rule.contains("app_id is \"WeChatAppEx.real\""));
    }
}
