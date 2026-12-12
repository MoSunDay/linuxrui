//! `--save-once` CLI mode (T5.5): apply one canned edit set to the
//! config file and exit — no Wayland connection, no dbus singleton,
//! no window. Built for the fault-matrix harness (concurrent saves,
//! ENOSPC, rename-interrupt, future-file read-only).
//!
//! The critical safety rule lives in [`apply::save_once_base`]: a file
//! this build cannot parse is **never** clobbered — a future version
//! (or corrupt document) refuses with `SETTINGS_SAVE_REFUSED
//! kind=<kind>` and a nonzero exit. A *missing* file proceeds with
//! defaults (first save writes a fresh v2 document, same as the UI).

use std::path::PathBuf;

use config_core::{Config, PanelPosition, ThemePreference};

use crate::apply;
use crate::model::Edits;

/// One parsed `--set key=value`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetEdit {
    Theme(ThemePreference),
    Blur(bool),
    Opacity(u8),
    Radius(u32),
    FontSize(u8),
    FontFamily(String),
    FontCjkFamily(String),
    FontMonoFamily(String),
    Hour12(bool),
    Height(u32),
    Position(PanelPosition),
    Animations(bool),
}

/// Pure `--set` parser. Accepted keys: `theme=light|dark|auto`,
/// `hour12=0|1`, `height=N` (schema bounds 8..=256), `position=top|bottom`
/// (Left/Right are not a bar this milestone), `animations=0|1`.
pub fn parse_set(raw: &str) -> Result<SetEdit, String> {
    let Some((key, value)) = raw.split_once('=') else {
        return Err(format!("--set expects key=value, got '{raw}'"));
    };
    match key {
        "theme" => match value {
            "light" => Ok(SetEdit::Theme(ThemePreference::Light)),
            "dark" => Ok(SetEdit::Theme(ThemePreference::Dark)),
            "auto" => Ok(SetEdit::Theme(ThemePreference::Auto)),
            other => Err(format!("theme must be light|dark|auto, got '{other}'")),
        },
        "blur" => match value {
            "0" => Ok(SetEdit::Blur(false)),
            "1" => Ok(SetEdit::Blur(true)),
            other => Err(format!("blur must be 0|1, got '{other}'")),
        },
        "opacity" => {
            let n: u8 = value
                .parse()
                .map_err(|_| format!("opacity must be an integer, got '{value}'"))?;
            let (lo, hi) = config_core::OPACITY_RANGE;
            if n < lo || n > hi {
                return Err(format!("opacity must be {lo}..={hi}, got {n}"));
            }
            Ok(SetEdit::Opacity(n))
        }
        "radius" => {
            let n: u32 = value
                .parse()
                .map_err(|_| format!("radius must be an integer, got '{value}'"))?;
            let (lo, hi) = config_core::CORNER_RADIUS_PX_RANGE;
            if n < lo || n > hi {
                return Err(format!("radius must be {lo}..={hi}, got {n}"));
            }
            Ok(SetEdit::Radius(n))
        }
        "font_size" => {
            let n: u8 = value
                .parse()
                .map_err(|_| format!("font_size must be an integer, got '{value}'"))?;
            let (lo, hi) = config_core::FONT_SIZE_PT_RANGE;
            if n < lo || n > hi {
                return Err(format!("font_size must be {lo}..={hi}, got {n}"));
            }
            Ok(SetEdit::FontSize(n))
        }
        "font_family" => {
            let v = value.trim();
            if v.is_empty() || v.chars().any(|c| c.is_control()) {
                return Err("font_family must be non-empty without control chars".into());
            }
            Ok(SetEdit::FontFamily(v.to_string()))
        }
        "font_cjk_family" => {
            let v = value.trim();
            if v.is_empty() || v.chars().any(|c| c.is_control()) {
                return Err("font_cjk_family must be non-empty without control chars".into());
            }
            Ok(SetEdit::FontCjkFamily(v.to_string()))
        }
        "font_mono_family" => {
            let v = value.trim();
            if v.is_empty() || v.chars().any(|c| c.is_control()) {
                return Err("font_mono_family must be non-empty without control chars".into());
            }
            Ok(SetEdit::FontMonoFamily(v.to_string()))
        }
        "hour12" => match value {
            "0" => Ok(SetEdit::Hour12(false)),
            "1" => Ok(SetEdit::Hour12(true)),
            other => Err(format!("hour12 must be 0|1, got '{other}'")),
        },
        "height" => {
            let n: u32 = value
                .parse()
                .map_err(|_| format!("height must be an integer, got '{value}'"))?;
            let (lo, hi) = config_core::PANEL_HEIGHT_PX_RANGE;
            if n < lo || n > hi {
                return Err(format!("height must be {lo}..={hi}, got {n}"));
            }
            Ok(SetEdit::Height(n))
        }
        "position" => match value {
            "top" => Ok(SetEdit::Position(PanelPosition::Top)),
            "bottom" => Ok(SetEdit::Position(PanelPosition::Bottom)),
            other => Err(format!("position must be top|bottom, got '{other}'")),
        },
        "animations" => match value {
            "0" => Ok(SetEdit::Animations(false)),
            "1" => Ok(SetEdit::Animations(true)),
            other => Err(format!("animations must be 0|1, got '{other}'")),
        },
        other => Err(format!(
            "unknown --set key '{other}' (theme|blur|opacity|radius|font_family|font_cjk_family|font_mono_family|font_size|hour12|height|position|animations)"
        )),
    }
}

/// Pure overlay of parsed sets onto the base document (stamped to the
/// current schema version, exactly like a UI save).
pub fn apply_sets(base: &Config, sets: &[SetEdit]) -> Config {
    let mut edits = Edits {
        theme: base.appearance.theme,
        blur: base.appearance.blur,
        opacity: base.appearance.opacity,
        corner_radius: base.appearance.corner_radius_px,
        font_family: base.appearance.font_family.clone(),
        font_cjk_family: base.appearance.font_cjk_family.clone(),
        font_mono_family: base.appearance.font_mono_family.clone(),
        font_size: base.appearance.font_size_pt,
        panel_height: base.panel.height_px,
        panel_position: match base.panel.position {
            PanelPosition::Bottom => PanelPosition::Bottom,
            _ => PanelPosition::Top,
        },
        hour12: base.clock.hour12,
        animations: base.animation.enable_animations,
    };
    for set in sets {
        match set {
            SetEdit::Theme(v) => edits.theme = *v,
            SetEdit::Blur(v) => edits.blur = *v,
            SetEdit::Opacity(v) => edits.opacity = *v,
            SetEdit::Radius(v) => edits.corner_radius = *v,
            SetEdit::FontSize(v) => edits.font_size = *v,
            SetEdit::FontFamily(v) => edits.font_family = v.clone(),
            SetEdit::FontCjkFamily(v) => edits.font_cjk_family = v.clone(),
            SetEdit::FontMonoFamily(v) => edits.font_mono_family = v.clone(),
            SetEdit::Hour12(v) => edits.hour12 = *v,
            SetEdit::Height(v) => edits.panel_height = *v,
            SetEdit::Position(v) => edits.panel_position = *v,
            SetEdit::Animations(v) => edits.animations = *v,
        }
    }
    apply::edits_to_config(base, &edits)
}

/// Run the mode; returns the process exit code. Tokens go to stdout
/// (CLI mode; the UI prints the same tokens on stderr with the
/// `m0-settings:` prefix — here the prefix rides along, the stream is
/// the only difference and the harness reads both).
pub fn run(path_arg: Option<PathBuf>, sets: &[SetEdit]) -> i32 {
    let Some(path) = path_arg.or_else(config_core::io::default_path) else {
        println!("m0-settings: SETTINGS_SAVE_ERR kind=no-path");
        return 1;
    };
    let loaded = if path.is_file() {
        config_core::io::load(&path)
    } else {
        // First save with no file yet: a fresh v2 document (T5.4 rule).
        Ok(Config::default())
    };
    match apply::save_once_base(loaded) {
        Ok(base) => {
            let cfg = apply_sets(&base, sets);
            match config_core::io::save(&path, &cfg) {
                Ok(()) => {
                    println!("m0-settings: SETTINGS_SAVE_OK path={}", path.display());
                    let rep = glass_ui::font_sync::sync_desktop_fonts(&cfg.appearance);
                    if rep.files_updated > 0 || rep.daemons_notified > 0 {
                        println!(
                            "m0-settings: FONT_SYNC files={} daemons={} pt={}",
                            rep.files_updated, rep.daemons_notified, cfg.appearance.font_size_pt
                        );
                    }
                    0
                }
                Err(e) => {
                    println!("m0-settings: SETTINGS_SAVE_ERR kind={}", e.fallback_kind());
                    1
                }
            }
        }
        Err(kind) => {
            // Never clobber a file this build cannot understand.
            println!("m0-settings: SETTINGS_SAVE_REFUSED kind={kind}");
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parser_accepts_the_canned_keys() {
        assert_eq!(
            parse_set("theme=dark"),
            Ok(SetEdit::Theme(ThemePreference::Dark))
        );
        assert_eq!(
            parse_set("theme=light"),
            Ok(SetEdit::Theme(ThemePreference::Light))
        );
        assert_eq!(
            parse_set("theme=auto"),
            Ok(SetEdit::Theme(ThemePreference::Auto))
        );
        assert_eq!(parse_set("hour12=0"), Ok(SetEdit::Hour12(false)));
        assert_eq!(parse_set("hour12=1"), Ok(SetEdit::Hour12(true)));
        assert_eq!(parse_set("height=64"), Ok(SetEdit::Height(64)));
        assert_eq!(
            parse_set("position=bottom"),
            Ok(SetEdit::Position(PanelPosition::Bottom))
        );
        assert_eq!(parse_set("animations=0"), Ok(SetEdit::Animations(false)));
    }

    #[test]
    fn parser_rejects_garbage() {
        assert!(parse_set("theme=solarized").is_err());
        assert!(parse_set("hour12=2").is_err());
        assert!(parse_set("height=4").is_err(), "below schema bounds");
        assert!(parse_set("height=9999").is_err(), "above schema bounds");
        assert!(
            parse_set("position=left").is_err(),
            "not a bar this milestone"
        );
        assert!(parse_set("animations=yes").is_err());
        assert!(parse_set("volume=11").is_err(), "unknown key");
        assert!(parse_set("novalue").is_err(), "no '='");
    }

    #[test]
    fn sets_overlay_base_and_preserve_untouched_fields() {
        let mut base = Config::default();
        base.panel.modules = vec!["clock".into(), "tray".into()];
        let cfg = apply_sets(
            &base,
            &[
                SetEdit::Theme(ThemePreference::Light),
                SetEdit::Height(56),
                SetEdit::Position(PanelPosition::Bottom),
            ],
        );
        assert_eq!(cfg.appearance.theme, ThemePreference::Light);
        assert_eq!(cfg.panel.height_px, 56);
        assert_eq!(cfg.panel.position, PanelPosition::Bottom);
        assert_eq!(
            cfg.panel.modules,
            vec!["clock".to_string(), "tray".to_string()]
        );
        assert_eq!(cfg.schema_version, config_core::CURRENT_SCHEMA_VERSION);
    }
}
