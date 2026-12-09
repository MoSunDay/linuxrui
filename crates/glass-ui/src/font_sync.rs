//! Single-source-of-truth desktop font & theme fan-out synchronization.
//!
//! Synchronizes `config_core::AppearanceConfig` (`font_family`, `font_size_pt`,
//! `theme`) across every UI toolkit in the Wayland session so the user tunes
//! one single font size in `m0-settings` instead of per-toolkit configs:
//!
//! - GTK3 & GTK4 (`settings.ini` + live `gsettings` when enabled)
//! - Qt5 & Qt6 (via `QT_QPA_PLATFORMTHEME=gtk3` inheriting the GTK settings above)
//! - Wayfire window titlebars (`wayfire.ini` `[decoration]`, live-reloaded)
//! - `foot` Wayland terminal (`foot/foot.ini`)
//! - XWayland / X11 apps (`xsettingsd/xsettingsd.conf` + `SIGHUP` + `xrdb`)
//! - `fcitx5` IME candidate popup (`fcitx5/conf/classicui.conf` + `fcitx5-remote -r`)
//! - `terminator-rust` (`terminator-rust/state.json` `font_size` in logical px)

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use config_core::{AppearanceConfig, ThemePreference, DEFAULT_FONT_FAMILY, FONT_SIZE_PT_RANGE};

use crate::fonts::FontScale;

/// Monospace family paired with the unified system font size.
pub const DEFAULT_MONO_FAMILY: &str = "DejaVu Sans Mono";
/// Monospace CJK fallback paired in `foot.ini`.
pub const DEFAULT_MONO_CJK_FALLBACK: &str = "Noto Sans Mono CJK SC";

/// How aggressively [`sync_desktop_fonts`] touches external desktop state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    /// Do not touch any external configs or daemons (tests / non-m0 sessions).
    Disabled,
    /// Only update files inside `$XDG_CONFIG_HOME` (safe for isolated preview/CI).
    FilesOnly,
    /// Update files inside `$XDG_CONFIG_HOME` AND trigger live `gsettings`,
    /// `xsettingsd`, `xrdb`, and `fcitx5-remote` reload in an active Wayland session.
    Full,
}

impl SyncMode {
    /// Resolve sync mode from process environment without risking host XFCE mutations.
    pub fn from_env() -> Self {
        if let Ok(val) = std::env::var("M0_FONT_SYNC") {
            return match val.trim().to_ascii_lowercase().as_str() {
                "0" | "off" | "false" | "none" => Self::Disabled,
                "files" | "files-only" => Self::FilesOnly,
                "1" | "on" | "true" | "full" => Self::Full,
                _ => Self::Disabled,
            };
        }
        let wayland = std::env::var("WAYLAND_DISPLAY")
            .ok()
            .is_some_and(|v| !v.is_empty());
        let is_m0 = std::env::var("XDG_SESSION_DESKTOP")
            .ok()
            .is_some_and(|v| v == "m0-wayfire");
        if wayland && is_m0 {
            Self::Full
        } else {
            Self::Disabled
        }
    }
}

/// Summary of targets updated during a sync pass.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub files_updated: usize,
    pub daemons_notified: usize,
}

/// Resolve `$XDG_CONFIG_HOME`, else `$HOME/.config`.
pub fn resolve_config_home() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg));
    }
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(|h| PathBuf::from(h).join(".config"))
}

/// Synchronize desktop fonts & theme using the environment-derived [`SyncMode`].
pub fn sync_desktop_fonts(cfg: &AppearanceConfig) -> SyncReport {
    let mode = SyncMode::from_env();
    if mode == SyncMode::Disabled {
        return SyncReport::default();
    }
    let Some(config_home) = resolve_config_home() else {
        return SyncReport::default();
    };
    sync_all_in(cfg, &config_home, mode == SyncMode::Full)
}

/// Synchronize all toolkit configs rooted under `config_home`.
/// When `live_daemons` is `true`, also updates `gsettings`, `xrdb`, `xsettingsd`, and `fcitx5`.
pub fn sync_all_in(cfg: &AppearanceConfig, config_home: &Path, live_daemons: bool) -> SyncReport {
    let mut report = SyncReport::default();
    let family = sanitize_family(&cfg.font_family);
    let (lo, hi) = FONT_SIZE_PT_RANGE;
    let pt = cfg.font_size_pt.clamp(lo, hi);
    let scale = FontScale::from_pt(pt);
    let dark = !matches!(cfg.theme, ThemePreference::Light);
    let icon_theme = effective_icon_theme(&cfg.icon_theme, dark);
    let font_spec = format!("{family} {pt}");
    let mono_spec = format!("{DEFAULT_MONO_FAMILY} {pt}");
    let dark_int = if dark { "1" } else { "0" };

    // 1. GTK3 & GTK4 settings.ini (also inherited by Qt5/Qt6 via QT_QPA_PLATFORMTHEME=gtk3).
    for sub in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
        let path = config_home.join(sub);
        let existing = fs::read_to_string(&path).unwrap_or_default();
        let updated = update_ini_section(
            &existing,
            "Settings",
            &[
                ("gtk-font-name", font_spec.clone()),
                ("gtk-icon-theme-name", icon_theme.clone()),
                ("gtk-application-prefer-dark-theme", dark_int.to_string()),
            ],
            false,
        );
        if write_if_changed(&path, &updated) {
            report.files_updated += 1;
        }
    }

    // 2. Wayfire window decoration titlebars (only when wayfire.ini exists under config_home).
    // Wayfire's simple decorator takes a font family name and derives glyph height from title_height.
    let wf_path = config_home.join("wayfire.ini");
    if wf_path.is_file() {
        if let Ok(existing) = fs::read_to_string(&wf_path) {
            let title_h = (scale.body_px * 150 / 100).clamp(24, 44);
            let updated = update_ini_section(
                &existing,
                "decoration",
                &[
                    ("font", family.clone()),
                    ("title_height", title_h.to_string()),
                ],
                true,
            );
            if write_if_changed(&wf_path, &updated) {
                report.files_updated += 1;
            }
        }
    }

    // 3. foot Wayland terminal (only when foot.ini exists under config_home).
    let foot_path = config_home.join("foot/foot.ini");
    if foot_path.is_file() {
        if let Ok(existing) = fs::read_to_string(&foot_path) {
            let foot_font =
                format!("{DEFAULT_MONO_FAMILY}:size={pt},{DEFAULT_MONO_CJK_FALLBACK}:size={pt}");
            let updated = update_ini_section(&existing, "main", &[("font", foot_font)], false);
            if write_if_changed(&foot_path, &updated) {
                report.files_updated += 1;
            }
        }
    }

    // 4. xsettingsd for XWayland / X11 apps (96 logical DPI * 1024 = 98304).
    let xsd_path = config_home.join("xsettingsd/xsettingsd.conf");
    let xsd_content = format!(
        "# Managed by m0-shell unified font sync\n\
         Gtk/FontName \"{font_spec}\"\n\
         Gtk/MonospaceFontName \"{mono_spec}\"\n\
         Gtk/ApplicationPreferDarkTheme {dark_int}\n\
         Net/IconThemeName \"{icon_theme}\"\n\
         Xft/DPI 98304\n\
         Xft/Antialias 1\n\
         Xft/Hinting 1\n\
         Xft/HintStyle \"hintslight\"\n\
         Xft/RGBA \"rgb\"\n"
    );
    if write_if_changed(&xsd_path, &xsd_content) {
        report.files_updated += 1;
    }

    // 5. fcitx5 classicui candidate popup (only when classicui.conf already exists).
    let fcitx_path = config_home.join("fcitx5/conf/classicui.conf");
    if fcitx_path.is_file() {
        if let Ok(existing) = fs::read_to_string(&fcitx_path) {
            let updated = update_fcitx5_classicui(&existing, &family, pt);
            if write_if_changed(&fcitx_path, &updated) {
                report.files_updated += 1;
            }
        }
    }

    // 6. terminator-rust logical pixel font_size (12pt -> 16.0, preserving all other JSON keys).
    let term_path = config_home.join("terminator-rust/state.json");
    if term_path.is_file() {
        if let Ok(existing) = fs::read_to_string(&term_path) {
            let updated = update_terminator_rust_state(&existing, scale.body_px);
            if write_if_changed(&term_path, &updated) {
                report.files_updated += 1;
            }
        }
    }

    if live_daemons {
        let color_scheme = if dark { "prefer-dark" } else { "prefer-light" };
        let gsettings_ops: [(&str, &str); 6] = [
            ("font-name", &font_spec),
            ("document-font-name", &font_spec),
            ("monospace-font-name", &mono_spec),
            ("icon-theme", &icon_theme),
            ("text-scaling-factor", "1.0"),
            ("color-scheme", color_scheme),
        ];
        let mut any_gs = false;
        for (key, val) in gsettings_ops {
            if run_quiet(
                "gsettings",
                &["set", "org.gnome.desktop.interface", key, val],
            ) {
                any_gs = true;
            }
        }
        if any_gs {
            report.daemons_notified += 1;
        }
        if run_quiet("pkill", &["-HUP", "-x", "xsettingsd"]) {
            report.daemons_notified += 1;
        }
        if run_quiet("fcitx5-remote", &["-r"]) {
            report.daemons_notified += 1;
        }
        if std::env::var("DISPLAY").ok().is_some_and(|d| !d.is_empty())
            && pipe_to_cmd("xrdb", &["-merge"], "Xft.dpi: 96\n")
        {
            report.daemons_notified += 1;
        }
    }

    report
}

fn effective_icon_theme(raw: &str, dark: bool) -> String {
    let cleaned = raw.trim();
    if cleaned.eq_ignore_ascii_case("Papirus-Dark") || cleaned.eq_ignore_ascii_case("Papirus-Light")
    {
        return if dark {
            "Papirus-Dark".to_string()
        } else {
            "Papirus-Light".to_string()
        };
    }
    if cleaned.is_empty() {
        "Papirus-Dark".to_string()
    } else {
        cleaned.to_string()
    }
}

fn sanitize_family(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != '\'')
        .collect();
    if cleaned.is_empty() {
        DEFAULT_FONT_FAMILY.to_string()
    } else {
        cleaned
    }
}

/// Update `updates` inside `[section]` of an INI file, preserving all comments,
/// formatting, and unrelated keys/sections verbatim.
pub fn update_ini_section(
    existing: &str,
    section: &str,
    updates: &[(&str, String)],
    spaced_eq: bool,
) -> String {
    let sep = if spaced_eq { " = " } else { "=" };
    let target_header = format!("[{section}]");
    let mut out: Vec<String> = Vec::new();
    let mut in_section = false;
    let mut found_section = false;
    let mut seen = vec![false; updates.len()];

    for raw_line in existing.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section {
                for (idx, (k, v)) in updates.iter().enumerate() {
                    if !seen[idx] {
                        out.push(format!("{k}{sep}{v}"));
                        seen[idx] = true;
                    }
                }
            }
            in_section = trimmed == target_header;
            if in_section {
                found_section = true;
            }
            out.push(raw_line.to_string());
            continue;
        }
        if in_section
            && !trimmed.is_empty()
            && !trimmed.starts_with('#')
            && !trimmed.starts_with(';')
        {
            if let Some((k, _)) = raw_line.split_once('=') {
                let key = k.trim();
                if let Some(idx) = updates.iter().position(|(uk, _)| *uk == key) {
                    out.push(format!("{}{sep}{}", updates[idx].0, updates[idx].1));
                    seen[idx] = true;
                    continue;
                }
            }
        }
        out.push(raw_line.to_string());
    }

    if in_section {
        for (idx, (k, v)) in updates.iter().enumerate() {
            if !seen[idx] {
                out.push(format!("{k}{sep}{v}"));
            }
        }
    } else if !found_section {
        if !out.is_empty() && !out.last().is_some_and(|l| l.is_empty()) {
            out.push(String::new());
        }
        out.push(target_header);
        for (k, v) in updates {
            out.push(format!("{k}{sep}{v}"));
        }
    }

    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

/// Update `Font`, `MenuFont`, and `TrayFont` in `fcitx5/conf/classicui.conf`.
pub fn update_fcitx5_classicui(existing: &str, family: &str, pt: u8) -> String {
    let updates = [
        ("Font", format!("\"{family} {pt}\"")),
        ("MenuFont", format!("\"{family} {pt}\"")),
        ("TrayFont", format!("\"{family} Bold {pt}\"")),
    ];
    let mut seen = [false; 3];
    let mut out: Vec<String> = Vec::new();
    for line in existing.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            if let Some((k, _)) = line.split_once('=') {
                let key = k.trim();
                if let Some(idx) = updates.iter().position(|(uk, _)| *uk == key) {
                    out.push(format!("{}={}", updates[idx].0, updates[idx].1));
                    seen[idx] = true;
                    continue;
                }
            }
        }
        out.push(line.to_string());
    }
    for (idx, (k, v)) in updates.iter().enumerate() {
        if !seen[idx] {
            out.push(format!("{k}={v}"));
        }
    }
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

/// Losslessly update numeric `"font_size": <num>` fields inside `terminator-rust/state.json`.
pub fn update_terminator_rust_state(existing: &str, logical_px: u32) -> String {
    let needle = "\"font_size\"";
    let mut out = String::with_capacity(existing.len() + 16);
    let mut rest = existing;
    while let Some(pos) = rest.find(needle) {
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
        out.push_str(&format!("{logical_px}.0"));
        rest = &num_start[num_len..];
    }
    out.push_str(rest);
    out
}

fn write_if_changed(path: &Path, content: &str) -> bool {
    if let Ok(prev) = fs::read_to_string(path) {
        if prev == content {
            return false;
        }
    }
    let Some(parent) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    let tmp = parent.join(format!(".{file_name}.m0tmp.{}", std::process::id()));
    let ok = (|| -> std::io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.flush()?;
        fs::rename(&tmp, path)
    })()
    .is_ok();
    if !ok {
        let _ = fs::remove_file(&tmp);
    }
    ok
}

fn run_quiet(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn pipe_to_cmd(program: &str, args: &[&str], stdin_data: &str) -> bool {
    let Ok(mut child) = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_data.as_bytes());
    }
    child.wait().is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_home(tag: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "glass-ui-fontsync-{}-{n}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn ini_updater_preserves_comments_and_other_sections() {
        let src = "# header\n[core]\nxwayland = true\n\n[decoration]\nfont = Old 9\ntitle_height = 28\nborder_size = 2\n\n[blur]\nmethod = kawase\n";
        let out = update_ini_section(
            src,
            "decoration",
            &[
                ("font", "Noto Sans 12".into()),
                ("title_height", "30".into()),
            ],
            true,
        );
        assert!(out.contains("# header\n[core]\nxwayland = true"));
        assert!(out.contains("font = Noto Sans 12\ntitle_height = 30\nborder_size = 2"));
        assert!(out.contains("[blur]\nmethod = kawase"));
    }

    #[test]
    fn terminator_rust_state_updates_all_font_size_fields_losslessly() {
        let src = "{\n    \"theme\": \"kanagawa-wave\",\n    \"settings\": {\n        \"opacity\": 1.0,\n        \"font_size\": 16.0\n    },\n    \"font_size\": 16.0\n}";
        let out = update_terminator_rust_state(src, 19);
        assert!(out.contains("\"theme\": \"kanagawa-wave\""));
        assert!(out.contains("\"opacity\": 1.0"));
        assert_eq!(out.matches("\"font_size\": 19.0").count(), 2);
    }

    #[test]
    fn sync_all_in_updates_gtk_wayfire_foot_xsettings_fcitx_and_terminator() {
        let home = temp_home("all");
        fs::write(
            home.join("wayfire.ini"),
            "[decoration]\nfont = Sans 10\ntitle_height = 30\n",
        )
        .unwrap();
        fs::create_dir_all(home.join("foot")).unwrap();
        fs::write(
            home.join("foot/foot.ini"),
            "[main]\nfont=DejaVu Sans Mono:size=10\npad=12x10\n",
        )
        .unwrap();
        fs::create_dir_all(home.join("fcitx5/conf")).unwrap();
        fs::write(
            home.join("fcitx5/conf/classicui.conf"),
            "# c\nFont=\"Sans 14\"\nMenuFont=\"Sans 10\"\n",
        )
        .unwrap();
        fs::create_dir_all(home.join("terminator-rust")).unwrap();
        fs::write(
            home.join("terminator-rust/state.json"),
            "{\"settings\":{\"font_size\":14.0},\"font_size\":14.0}",
        )
        .unwrap();

        let cfg = AppearanceConfig {
            theme: ThemePreference::Dark,
            font_family: "Noto Sans".into(),
            font_size_pt: 12,
            ..AppearanceConfig::default()
        };
        let rep = sync_all_in(&cfg, &home, false);
        assert_eq!(rep.files_updated, 7);

        let gtk3 = fs::read_to_string(home.join("gtk-3.0/settings.ini")).unwrap();
        assert!(gtk3.contains("gtk-font-name=Noto Sans 12"));
        assert!(gtk3.contains("gtk-application-prefer-dark-theme=1"));

        let wf = fs::read_to_string(home.join("wayfire.ini")).unwrap();
        assert!(wf.contains("font = Noto Sans\n"));
        assert!(wf.contains("title_height = 24"));

        let foot = fs::read_to_string(home.join("foot/foot.ini")).unwrap();
        assert!(foot.contains("font=DejaVu Sans Mono:size=12,Noto Sans Mono CJK SC:size=12"));

        let xsd = fs::read_to_string(home.join("xsettingsd/xsettingsd.conf")).unwrap();
        assert!(xsd.contains("Gtk/FontName \"Noto Sans 12\""));
        assert!(xsd.contains("Xft/DPI 98304"));

        let fcitx = fs::read_to_string(home.join("fcitx5/conf/classicui.conf")).unwrap();
        assert!(fcitx.contains("Font=\"Noto Sans 12\""));
        assert!(fcitx.contains("MenuFont=\"Noto Sans 12\""));
        assert!(fcitx.contains("TrayFont=\"Noto Sans Bold 12\""));

        let term = fs::read_to_string(home.join("terminator-rust/state.json")).unwrap();
        assert_eq!(term.matches("\"font_size\":16.0").count(), 2);

        // Idempotent second run writes nothing.
        let rep2 = sync_all_in(&cfg, &home, false);
        assert_eq!(rep2.files_updated, 0);
        let _ = fs::remove_dir_all(&home);
    }
}
