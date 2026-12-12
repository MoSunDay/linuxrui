//! Pure XWayland DPI calculation for Wayfire `force_xwayland_scaling` support.
//!
//! When Wayfire 0.11+ runs with `[workarounds] force_xwayland_scaling = true`
//! (signaled by `M0_XWAYLAND_SCALING=1` from `m0-glass-session`), XWayland
//! exposes the physical display resolution instead of the logical scaled
//! resolution. XWayland apps (Qt/WeChat, GTK/Xft, fcitx5 X11 popup, xterm)
//! therefore need `Xft.dpi = round(96 * output_scale)` and
//! `Xft/DPI = dpi * 1024` to render crisp 1:1 physical pixels at the exact
//! logical UI size. Under legacy Wayfire 0.8 (`M0_XWAYLAND_SCALING=0` or unset)
//! XWayland is compositor-upscaled from 1x, so DPI stays at 96.

/// Standard unscaled Xft DPI (96 DPI = 1.0x).
pub const BASE_XFT_DPI: u32 = 96;
/// Lower bound for computed XWayland Xft DPI.
pub const MIN_XFT_DPI: u32 = 96;
/// Upper bound for computed XWayland Xft DPI (3.0x).
pub const MAX_XFT_DPI: u32 = 288;

/// Return `true` if `wayfire_ini` sets `force_xwayland_scaling = true` under `[workarounds]`.
pub fn parse_force_xwayland_scaling(wayfire_ini: &str) -> bool {
    let mut in_workarounds = false;
    for raw_line in wayfire_ini.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_workarounds = trimmed == "[workarounds]";
            continue;
        }
        if in_workarounds {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "force_xwayland_scaling" {
                    return parse_bool_flag(v);
                }
            }
        }
    }
    false
}

/// Extract the first valid positive `scale = <float>` from `[output:*]` sections in `wayfire_ini`.
pub fn parse_primary_output_scale(wayfire_ini: &str) -> Option<f64> {
    let mut in_output = false;
    for raw_line in wayfire_ini.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_output = trimmed.starts_with("[output:");
            continue;
        }
        if in_output {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "scale" {
                    if let Ok(scale) = v.trim().parse::<f64>() {
                        if scale.is_finite() && scale > 0.0 {
                            return Some(scale.clamp(0.5, 4.0));
                        }
                    }
                }
            }
        }
    }
    None
}

/// Compute target XWayland `Xft.dpi` from `wayfire.ini` content and `M0_XWAYLAND_SCALING` value.
pub fn resolve_xwayland_dpi(wayfire_ini: Option<&str>, xwayland_scaling_env: Option<&str>) -> u32 {
    if !xwayland_scaling_env.is_some_and(parse_bool_flag) {
        return BASE_XFT_DPI;
    }
    let Some(ini) = wayfire_ini else {
        return BASE_XFT_DPI;
    };
    if !parse_force_xwayland_scaling(ini) {
        return BASE_XFT_DPI;
    }
    let scale = parse_primary_output_scale(ini).unwrap_or(1.0);
    ((BASE_XFT_DPI as f64) * scale)
        .round()
        .clamp(MIN_XFT_DPI as f64, MAX_XFT_DPI as f64) as u32
}

/// Resolve target XWayland `Xft.dpi` reading `M0_XWAYLAND_SCALING` from the process environment.
pub fn resolve_xwayland_dpi_from_env(wayfire_ini: Option<&str>) -> u32 {
    let env_val = std::env::var("M0_XWAYLAND_SCALING").ok();
    resolve_xwayland_dpi(wayfire_ini, env_val.as_deref())
}

/// Convert `Xft.dpi` integer (e.g. `144`) into `xsettingsd` `Xft/DPI` units (`dpi * 1024`).
pub fn xsettings_dpi_units(dpi: u32) -> u32 {
    dpi.saturating_mul(1024)
}

fn parse_bool_flag(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_WF_INI: &str = "\
[output:eDP-1]
mode = 2880x1920@120000
scale = 1.5

[workarounds]
dynamic_repaint_delay = true
force_xwayland_scaling = true
";

    #[test]
    fn scaled_xwayland_computes_144_dpi_at_1_5x() {
        let dpi = resolve_xwayland_dpi(Some(SAMPLE_WF_INI), Some("1"));
        assert_eq!(dpi, 144);
        assert_eq!(xsettings_dpi_units(dpi), 147_456);
    }

    #[test]
    fn scaled_xwayland_computes_192_dpi_at_2x() {
        let ini = "[output:DP-1]\nscale = 2.0\n[workarounds]\nforce_xwayland_scaling = true\n";
        let dpi = resolve_xwayland_dpi(Some(ini), Some("true"));
        assert_eq!(dpi, 192);
        assert_eq!(xsettings_dpi_units(dpi), 196_608);
    }

    #[test]
    fn legacy_wayfire_env_zero_or_unset_stays_at_96_dpi() {
        assert_eq!(resolve_xwayland_dpi(Some(SAMPLE_WF_INI), Some("0")), 96);
        assert_eq!(resolve_xwayland_dpi(Some(SAMPLE_WF_INI), None), 96);
    }

    #[test]
    fn disabled_force_xwayland_scaling_stays_at_96_dpi() {
        let ini = "[output:eDP-1]\nscale = 1.5\n[workarounds]\nforce_xwayland_scaling = false\n";
        assert_eq!(resolve_xwayland_dpi(Some(ini), Some("1")), 96);
    }
}
